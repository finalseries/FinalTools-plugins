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

    /// Whether there may be other devices or sessions. What changes from here on is told again.
    fn take(&self) -> bool {
        self.read.store(false, Ordering::SeqCst);
        self.list.swap(false, Ordering::SeqCst)
    }
}

/// Windows' mixer.
pub trait Mixer {
    /// The devices and sessions there are now, which are listened to from here on. None when Windows does not answer.
    fn list(&mut self) -> Option<Vec<Output>>;
    /// The volumes of those listed last. None when they are to be listed again.
    fn read(&mut self) -> Option<Vec<Output>>;
    fn set(&mut self, key: &Key, change: Change);
}

/// The thread, until a `Stop`: `tell` gets what each look found and the number of the last wish that was done before it.
///
/// The first change is looked at at once and the next ones [`GAP`] after it, together. Of the wishes that wait for the same
/// volume only the newest is done.
pub fn work(
    mixer: &mut impl Mixer,
    marks: &Marks,
    orders: &Receiver<Order>,
    mut tell: impl FnMut(Option<Vec<Device>>, u64),
) {
    let mut numbers = Numbers::default();
    let mut through = 0;
    let mut listed = false;
    let mut free = Instant::now();
    let mut look = Some(free);
    loop {
        let now = Instant::now();
        if look.is_some_and(|at| at <= now) {
            let list = marks.take() || !listed;
            let read = if list { None } else { mixer.read() };
            let found = read.or_else(|| mixer.list());
            listed = found.is_some();
            free = Instant::now() + GAP;
            look = found.as_ref().is_none_or(Vec::is_empty).then(|| {
                listed = false;
                Instant::now() + RETRY
            });
            tell(found.map(|f| numbers.devices(f)), through);
            continue;
        }
        let first = match look {
            Some(at) => orders.recv_timeout(at - now),
            None => orders.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let first = match first {
            Ok(order) => order,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let mut wishes: Vec<(u32, Change)> = Vec::new();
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
        for (id, change) in wishes {
            if let Some(key) = numbers.key(id) {
                mixer.set(key, change);
            }
        }
        if stop {
            return;
        }
        look = Some(look.map_or(free, |at| at.min(free)));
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
        lists: Vec<Option<Vec<Output>>>,
        reads: Vec<Option<Vec<Output>>>,
        volume: f32,
    }

    impl Fake {
        fn usual(&self) -> Option<Vec<Output>> {
            let web = session(program("web.exe"), "Web", self.volume, false, false);
            Some(vec![output("a", vec![web])])
        }
    }

    impl Mixer for Fake {
        fn list(&mut self) -> Option<Vec<Output>> {
            self.did.push("list".into());
            self.lists.pop().unwrap_or_else(|| self.usual())
        }

        fn read(&mut self) -> Option<Vec<Output>> {
            self.did.push("read".into());
            self.reads.pop().unwrap_or_else(|| self.usual())
        }

        fn set(&mut self, key: &Key, change: Change) {
            let of = if key.owner.is_some() {
                "web"
            } else {
                &key.output
            };
            self.did.push(format!("{of} {change:?}"));
            if let Change::Percent(p) = change {
                self.volume = p as f32 / 100.0;
            }
        }
    }

    /// Runs the loop on `fake`; `then` is called after each look with its count, what it found and how far the wishes
    /// were done, and gives orders or marks. It ends with a `Stop`.
    fn run(
        fake: &mut Fake,
        mut then: impl FnMut(usize, Option<Vec<Device>>, u64, &Marks, &Sender<Order>),
    ) {
        let (tx, rx) = channel();
        let marks = Marks::new(tx.clone());
        let mut looks = 0;
        work(fake, &marks, &rx, |found, through| {
            looks += 1;
            then(looks, found, through, &marks, &tx);
        });
    }

    fn set(id: u32, change: Change, number: u64) -> Order {
        Order::Set { id, change, number }
    }

    #[test]
    fn of_the_wishes_that_wait_the_newest_is_done_and_then_seen() {
        let mut fake = Fake::default();
        let mut last = None;
        run(&mut fake, |look, found, through, _, to| {
            if look == 1 {
                assert_eq!(through, 0);
                for (at, p) in [10, 20, 30].into_iter().enumerate() {
                    to.send(set(1, Change::Percent(p), at as u64 + 1)).unwrap();
                }
                to.send(set(1, Change::Muted(true), 4)).unwrap();
                to.send(set(2, Change::Percent(5), 5)).unwrap();
                to.send(set(1, Change::Percent(40), 6)).unwrap();
                to.send(set(77, Change::Percent(40), 7)).unwrap();
            } else {
                last = Some((found.unwrap()[0].programs[0].percent, through));
                // Done though the panel closes with it.
                to.send(set(2, Change::Muted(false), 8)).unwrap();
                to.send(Order::Stop).unwrap();
                to.send(set(2, Change::Muted(true), 9)).unwrap();
            }
        });
        assert_eq!(last, Some((40, 7)));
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
            lists: vec![Some(Vec::new()), None],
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
}
