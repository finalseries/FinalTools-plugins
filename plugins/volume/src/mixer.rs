//! What Windows says of its volumes made into what the panel shows, and the loop of the thread that asks it.
//!
//! Windows has sessions: a program may have several, and a browser has many. The person has programs. So the sessions of
//! one program on one device are one [`Program`] here, and what the person sets goes to all of them.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// The least time between two looks at the volumes.
pub const GAP: Duration = Duration::from_millis(50);
/// When to look again though nothing was heard, while there is no device or Windows does not answer.
pub const RETRY: Duration = Duration::from_secs(2);
/// Characters of a name that are shown. Names come from other programs.
pub const MAX_NAME: usize = 40;

/// Whose sound a session is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Owner {
    System,
    /// The path of its program, in lower case.
    Program(String),
    /// Windows' identifier of a session whose program it does not tell.
    Unknown(String),
}

/// A session as Windows has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub owner: Owner,
    /// Of its program; empty when there is none.
    pub name: String,
    /// From 0 to 1, of the device's.
    pub volume: f32,
    pub muted: bool,
    pub playing: bool,
}

/// A playback device as Windows has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub id: String,
    pub name: String,
    pub default: bool,
    pub volume: f32,
    pub muted: bool,
    pub sessions: Vec<Session>,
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
    pub name: String,
    pub default: bool,
    pub percent: i32,
    pub muted: bool,
    pub programs: Vec<Program>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub id: u32,
    pub name: String,
    /// The loudest of its sessions.
    pub percent: i32,
    /// All of its sessions are.
    pub muted: bool,
    pub playing: bool,
    pub system: bool,
}

/// The numbers the panel knows the volumes by, given at first sight and never to another.
#[derive(Default)]
pub struct Numbers {
    ids: HashMap<Key, u32>,
    keys: Vec<Key>,
}

impl Numbers {
    fn of(&mut self, key: Key) -> u32 {
        *self.ids.entry(key).or_insert_with_key(|key| {
            self.keys.push(key.clone());
            self.keys.len() as u32
        })
    }

    pub fn key(&self, id: u32) -> Option<&Key> {
        self.keys.get(usize::try_from(id).ok()?.checked_sub(1)?)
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
            let percent = percent(s.volume);
            match programs.iter_mut().find(|p| p.id == id) {
                Some(p) => {
                    p.percent = p.percent.max(percent);
                    p.muted &= s.muted;
                    p.playing |= s.playing;
                }
                None => programs.push(Program {
                    id,
                    name: if system {
                        "系统声音".into()
                    } else {
                        named(&s.name, "未知应用")
                    },
                    percent,
                    muted: s.muted,
                    playing: s.playing,
                    system,
                }),
            }
        }
        Device {
            id: self.of(Key {
                output: output.id,
                owner: None,
            }),
            name: named(&output.name, "未知设备"),
            default: output.default,
            percent: percent(output.volume),
            muted: output.muted,
            programs,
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

/// What there is to hear.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
    pub outputs: Vec<Output>,
    /// Nothing is left out because it gave no answer. What is left out tells nobody when it is there again.
    pub whole: bool,
}

/// Windows' mixer.
pub trait Mixer {
    /// The devices and sessions there are now, which are listened to from here on. None when Windows does not answer.
    fn list(&mut self) -> Option<Listing>;
    /// The volumes of those listed last. None when they are to be listed again.
    fn read(&mut self) -> Option<Vec<Output>>;
    /// Whether Windows took it, for each session it is for.
    fn set(&mut self, key: &Key, change: Change) -> bool;
}

/// What became of the person's wishes, up to a look at the volumes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Done {
    /// The number of the last one that was tried.
    pub through: u64,
    /// The volumes that Windows did not change to the percentage asked for since the look before.
    pub refused: Vec<u32>,
}

/// The thread, until a `Stop`: `tell` gets what each look found and what was done before it.
///
/// The first change is looked at at once and the next ones [`GAP`] after it, together. Of the wishes that wait for the same
/// volume only the newest is done.
pub fn work(
    mixer: &mut impl Mixer,
    marks: &Marks,
    orders: &Receiver<Order>,
    tell: impl FnMut(Option<Vec<Device>>, &Done),
) {
    let mut worker = Worker {
        mixer,
        marks,
        tell,
        numbers: Numbers::default(),
        done: Done::default(),
        listed: false,
        next: None,
        again: None,
        free: Instant::now(),
    };
    worker.look();
    while worker.turn(orders) {}
}

struct Worker<'a, M, T> {
    mixer: &'a mut M,
    marks: &'a Marks,
    tell: T,
    numbers: Numbers,
    done: Done,
    /// Windows answered the last time.
    listed: bool,
    /// When to look. None until something changes.
    next: Option<Instant>,
    /// When to list again though nothing was heard: something is missing.
    again: Option<Instant>,
    /// When the next look may be at the earliest.
    free: Instant,
}

impl<M: Mixer, T: FnMut(Option<Vec<Device>>, &Done)> Worker<'_, M, T> {
    fn look(&mut self) {
        let due = self.again.is_some_and(|at| at <= Instant::now());
        let list = self.marks.take() || !self.listed || due;
        let read = if list { None } else { self.mixer.read() };
        let found = read.or_else(|| {
            let listing = self.mixer.list();
            let whole = |l: &Listing| l.whole && !l.outputs.is_empty();
            self.again = (!listing.as_ref().is_some_and(whole)).then(|| Instant::now() + RETRY);
            self.listed = listing.is_some();
            listing.map(|l| l.outputs)
        });
        (self.next, self.free) = (None, Instant::now() + GAP);
        (self.tell)(found.map(|f| self.numbers.devices(f)), &self.done);
        self.done.refused.clear();
    }

    /// Waits for what comes first and does it. False when it was a `Stop`.
    fn turn(&mut self, orders: &Receiver<Order>) -> bool {
        let now = Instant::now();
        let first = match self.next.into_iter().chain(self.again).min() {
            Some(at) if at <= now => Err(RecvTimeoutError::Timeout),
            Some(at) => orders.recv_timeout(at - now),
            None => orders.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let first = match first {
            Ok(order) => order,
            Err(RecvTimeoutError::Timeout) => {
                self.look();
                return true;
            }
            Err(RecvTimeoutError::Disconnected) => return false,
        };
        let mut wishes: Vec<(u32, Change)> = Vec::new();
        let mut through = self.done.through;
        let mut stop = false;
        for order in std::iter::once(first).chain(orders.try_iter()) {
            match order {
                Order::Look => {}
                Order::Set { id, change, number } => {
                    let same =
                        |c: &Change| std::mem::discriminant(c) == std::mem::discriminant(&change);
                    wishes.retain(|(of, c)| *of != id || !same(c));
                    wishes.push((id, change));
                    through = number;
                }
                Order::Stop => {
                    stop = true;
                    break;
                }
            }
        }
        // A session that came meanwhile is its program's too.
        if !wishes.is_empty() && (self.marks.to_list() || !self.listed) {
            self.look();
        }
        for (id, change) in wishes {
            let key = self.numbers.key(id);
            let took = key.is_some_and(|key| self.mixer.set(key, change));
            if let (Change::Percent(_), false) = (change, took) {
                self.done.refused.push(id);
            }
        }
        self.done.through = through;
        self.next = Some(self.next.map_or(self.free, |at| at.min(self.free)));
        !stop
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
            volume,
            muted,
            playing,
        }
    }

    fn program(path: &str) -> Owner {
        Owner::Program(path.into())
    }

    fn output(id: &str, sessions: Vec<Session>) -> Output {
        Output {
            id: id.into(),
            name: id.into(),
            default: id == "a",
            volume: 0.6,
            muted: false,
            sessions,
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
            .map(|p| (p.name.as_str(), p.percent, p.muted, p.playing, p.system))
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

    /// Does as it is told, and writes that down.
    #[derive(Default)]
    struct Fake {
        did: Vec<String>,
        /// What the next `list` and `read` give; the usual once empty.
        lists: Vec<Option<Listing>>,
        reads: Vec<Option<Vec<Output>>>,
        volume: f32,
        refuses: bool,
    }

    impl Fake {
        fn usual(&self) -> Option<Vec<Output>> {
            let web = session(program("web.exe"), "Web", self.volume, false, false);
            Some(vec![output("a", vec![web])])
        }
    }

    impl Mixer for Fake {
        fn list(&mut self) -> Option<Listing> {
            self.did.push("list".into());
            self.lists.pop().unwrap_or_else(|| self.usual().map(whole))
        }

        fn read(&mut self) -> Option<Vec<Output>> {
            self.did.push("read".into());
            self.reads.pop().unwrap_or_else(|| self.usual())
        }

        fn set(&mut self, key: &Key, change: Change) -> bool {
            let of = if key.owner.is_some() {
                "web"
            } else {
                &key.output
            };
            self.did.push(format!("{of} {change:?}"));
            if let (Change::Percent(p), false) = (change, self.refuses) {
                self.volume = p as f32 / 100.0;
            }
            !self.refuses
        }
    }

    fn whole(outputs: Vec<Output>) -> Listing {
        Listing {
            outputs,
            whole: true,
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
        work(fake, &marks, &rx, |found, done| {
            looks += 1;
            then(looks, found, done, &marks, &tx);
        });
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
                last = Some((found.unwrap()[0].programs[0].percent, done.clone()));
                // Done though the panel closes with it.
                to.send(set(2, Change::Muted(false), 8)).unwrap();
                to.send(Order::Stop).unwrap();
                to.send(set(2, Change::Muted(true), 9)).unwrap();
            }
        });
        let done = Done {
            through: 7,
            refused: vec![77],
        };
        assert_eq!(last, Some((40, done)));
        assert_eq!(
            fake.did,
            [
                "list",
                "web Muted(true)",
                "a Percent(5)",
                "web Percent(40)",
                "read",
                "a Muted(false)"
            ]
        );
    }

    #[test]
    fn many_changes_are_one_look_a_moment_later() {
        let mut fake = Fake::default();
        let mut at = Vec::new();
        run(&mut fake, |look, _, _, marks, to| {
            at.push(Instant::now());
            match look {
                1 | 2 => (0..500).for_each(|_| marks.read()),
                3 => (0..500).for_each(|_| marks.list()),
                _ => to.send(Order::Stop).unwrap(),
            }
        });
        assert_eq!(fake.did, ["list", "read", "read", "list"]);
        assert!(at.windows(2).all(|w| w[1] - w[0] >= GAP), "{at:?}");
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
        run(&mut fake, |_, found, _, _, to| {
            seen.push(found.map(|f| f.len()));
            if seen.len() == 3 {
                to.send(Order::Stop).unwrap();
            }
        });
        assert_eq!(seen, [None, Some(0), Some(1)]);
        assert_eq!(fake.did, ["list"; 3]);
        assert!(began.elapsed() >= 2 * RETRY);
    }

    #[test]
    fn what_gave_no_answer_is_listed_again_and_the_rest_is_there_meanwhile() {
        let part = Fake::default().usual().map(|outputs| Listing {
            outputs,
            whole: false,
        });
        let mut fake = Fake {
            lists: vec![part],
            ..Fake::default()
        };
        let began = Instant::now();
        run(&mut fake, |look, found, _, marks, to| {
            assert_eq!(found.unwrap().len(), 1);
            match look {
                1 | 2 => marks.read(),
                3 => {}
                _ => to.send(Order::Stop).unwrap(),
            }
        });
        assert_eq!(fake.did, ["list", "read", "read", "list"]);
        assert!(began.elapsed() >= RETRY);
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
        assert_eq!(fake.did, ["list", "list", "web Muted(true)", "read"]);
        assert_eq!(seen, [0, 0, 1]);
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
        let done = |through, refused| Done { through, refused };
        assert_eq!(seen, [done(0, vec![]), done(2, vec![1]), done(2, vec![])]);
    }
}
