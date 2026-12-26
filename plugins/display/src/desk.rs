//! The loop of the thread that talks with the monitors.
//!
//! A word to a monitor takes some 50 ms and nothing tells when its own buttons changed the brightness. So the person's
//! wishes go first, of those for one monitor only the newest is done, and in between the monitors are read again, one at a
//! time, while the panel can be seen. It also looks whether the person went to another window.

use std::collections::{HashSet, VecDeque};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::time::{Duration, Instant};

use crate::edid::Spec;

/// How long after the last word with the monitors they are read again.
pub const EVERY: Duration = Duration::from_secs(3);
/// How often to look where the person is.
pub const TICK: Duration = Duration::from_millis(100);
/// How long another window must be in front before the person counts as gone: some come only for a moment.
pub const GRACE: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// The person's wish for a monitor, from 0 to 100. `number` grows from one to the next.
    Set {
        id: u32,
        percent: i32,
        number: u64,
    },
    /// Another refresh rate, for good with `keep`, otherwise until the person signs out.
    Rate {
        id: u32,
        rate: u32,
        keep: bool,
    },
    Hdr {
        id: u32,
        on: bool,
    },
    /// All screens off, until a key or the mouse.
    Off,
    /// After what was asked before it.
    Stop,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Screen {
    /// The same for as long as the panel is open.
    pub id: u32,
    /// Where it is, in words; empty for one alone.
    pub place: String,
    /// The maker and the model, such as `ASUS XG27ACS`.
    pub model: Option<String>,
    /// Windows' path of it, by which the person's name for it is kept. The same the next time, in the same socket.
    pub path: Option<String>,
    /// A laptop's own, which cannot be asked this way.
    pub built_in: bool,
    /// The number of the maker's logo in [`crate::maker`].
    pub logo: u32,
    pub spec: Spec,
    /// The way it is connected, such as `HDMI`.
    pub link: Option<&'static str>,
    /// The resolution it is driven at, 0 by 0 when that is not known.
    pub size: (u32, u32),
    /// In hertz.
    pub rate: u32,
    /// Those there are to choose from.
    pub rates: Vec<u32>,
    /// Whether it is on. None for one that cannot.
    pub hdr: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// The monitors there are, in the order they are shown.
    Screens(Vec<Screen>),
    /// What a monitor said, none when it does not answer. `through` is the number of the last wish known before it.
    Read {
        id: u32,
        percent: Option<i32>,
        through: u64,
    },
    /// Wish `number` was handed to the monitor, or it did not take it.
    Set { id: u32, number: u64, took: bool },
    /// It is driven at `rate` now, or stayed as it was.
    Rate {
        id: u32,
        rate: u32,
        took: bool,
        at: Instant,
    },
    /// HDR is on or off as asked, or stayed as it was.
    Hdr { id: u32, on: bool, took: bool },
    /// Told again and again.
    Time(Instant),
    /// The person is at another window. Told again and again while they are.
    Left,
}

/// The monitors on the desk.
pub trait Desk {
    /// The monitors, when they or their names are others than at the last call. `anew` lets go of what is known of them.
    fn screens(&mut self, anew: bool) -> Option<Vec<Screen>>;
    /// `once` for one that did not answer before: not to wait for it long.
    fn read(&mut self, id: u32, once: bool) -> Option<i32>;
    fn set(&mut self, id: u32, percent: i32) -> bool;
    fn rate(&mut self, id: u32, rate: u32, keep: bool) -> bool;
    fn hdr(&mut self, id: u32, on: bool) -> bool;
    fn off(&mut self);
    /// Whether the panel can be seen.
    fn shown(&self) -> bool;
    /// Whether another window is in front of the panel's.
    fn away(&mut self) -> bool;
}

#[derive(Default)]
struct Wishes {
    waiting: VecDeque<Order>,
    last: u64,
    stop: bool,
}

impl Wishes {
    fn take(&mut self, order: Order) {
        match order {
            Order::Set { id, number, .. } => {
                let older = |w: &Order| matches!(w, Order::Set { id: of, .. } if *of == id);
                self.waiting.retain(|w| !older(w));
                self.waiting.push_back(order);
                self.last = number;
            }
            Order::Stop => self.stop = true,
            _ => self.waiting.push_back(order),
        }
    }
}

/// The thread, until a `Stop`.
pub fn work(desk: &mut impl Desk, orders: &Receiver<Order>, mut tell: impl FnMut(News)) {
    let mut wishes = Wishes::default();
    let mut ids: Vec<u32> = Vec::new();
    let mut to_read: VecDeque<u32> = VecDeque::new();
    // Those that did not answer once, to be asked again anew, and those that did not then either: they are still asked each
    // time, as the person may be in the monitor's menu to let it answer.
    let mut doubted: HashSet<u32> = HashSet::new();
    let mut silent: HashSet<u32> = HashSet::new();
    let mut anew = false;
    let mut seen = false;
    let mut next = Instant::now();
    let mut away: Option<Instant> = None;
    loop {
        while !wishes.stop {
            match orders.try_recv() {
                Ok(order) => wishes.take(order),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => wishes.stop = true,
            }
        }
        if let Some(order) = wishes.waiting.pop_front() {
            next = Instant::now();
            match order {
                Order::Set {
                    id,
                    percent,
                    number,
                } => {
                    let took = desk.set(id, percent);
                    tell(News::Set { id, number, took });
                    anew |= !took;
                    next = Instant::now() + if took { EVERY } else { Duration::ZERO };
                }
                Order::Rate { id, rate, keep } => {
                    let took = desk.rate(id, rate, keep);
                    let at = Instant::now();
                    tell(News::Rate { id, rate, took, at });
                    anew = true;
                }
                Order::Hdr { id, on } => {
                    let took = desk.hdr(id, on);
                    tell(News::Hdr { id, on, took });
                    anew = true;
                }
                Order::Off => desk.off(),
                Order::Stop => {}
            }
            continue;
        }
        if wishes.stop {
            return;
        }
        if !desk.away() {
            away = None;
        } else if away.get_or_insert_with(Instant::now).elapsed() >= GRACE {
            tell(News::Left);
        }
        tell(News::Time(Instant::now()));
        if !to_read.is_empty() && !desk.shown() {
            to_read.clear();
            seen = false;
        }
        if let Some(id) = to_read.pop_front() {
            let percent = desk.read(id, silent.contains(&id));
            if percent.is_some() {
                doubted.remove(&id);
                silent.remove(&id);
            } else if doubted.insert(id) {
                anew = true;
                next = Instant::now();
                continue;
            } else {
                silent.insert(id);
            }
            tell(News::Read {
                id,
                percent,
                through: wishes.last,
            });
            continue;
        }
        let now = Instant::now();
        let was = std::mem::replace(&mut seen, desk.shown());
        if seen && (!was || next <= now) {
            if !was {
                doubted.clear();
                silent.clear();
            }
            if let Some(screens) = desk.screens(std::mem::take(&mut anew)) {
                doubted.clear();
                silent.clear();
                let asked = screens.iter().filter(|s| !s.built_in);
                ids = asked.map(|s| s.id).collect();
                tell(News::Screens(screens));
            }
            to_read = ids.iter().copied().collect();
            next = Instant::now() + EVERY;
            continue;
        }
        let wait = if seen { TICK.min(next - now) } else { TICK };
        match orders.recv_timeout(wait) {
            Ok(order) => wishes.take(order),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => wishes.stop = true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::mpsc::{channel, Sender};

    #[derive(Debug, PartialEq, Eq, Clone, Copy)]
    enum Did {
        Listed {
            anew: bool,
        },
        Read(u32),
        /// One that did not answer before.
        ReadOnce(u32),
        Set(u32, i32),
        Rate(u32, u32, bool),
        Hdr(u32, bool),
        Off,
    }

    struct Fake {
        levels: Vec<Option<i32>>,
        told: usize,
        takes: bool,
        /// How often it says from here on that it cannot be seen.
        hidden: Rc<Cell<u32>>,
        away: bool,
        built_in: Option<u32>,
        did: Vec<Did>,
        during: Vec<(Did, Order)>,
        to: Sender<Order>,
    }

    impl Fake {
        fn new(levels: &[Option<i32>]) -> (Fake, Receiver<Order>) {
            let (to, orders) = channel();
            let fake = Fake {
                levels: levels.to_vec(),
                told: 0,
                takes: true,
                hidden: Rc::default(),
                away: false,
                built_in: None,
                did: vec![],
                during: vec![],
                to,
            };
            (fake, orders)
        }

        /// The orders that come while this is done, are sent.
        fn done(&mut self, did: Did) {
            self.did.push(did);
            let (now, later) = self.during.drain(..).partition(|(at, _)| *at == did);
            self.during = later;
            let now: Vec<(Did, Order)> = now;
            now.into_iter().for_each(|(_, o)| self.to.send(o).unwrap());
        }

        fn run(&mut self, orders: &Receiver<Order>) -> Vec<News> {
            let mut news = Vec::new();
            work(self, orders, |n| kept(n, &mut news));
            news
        }
    }

    fn kept(one: News, news: &mut Vec<News>) {
        if !matches!(one, News::Time(_)) {
            news.push(one);
        }
    }

    impl Desk for Fake {
        fn screens(&mut self, anew: bool) -> Option<Vec<Screen>> {
            self.done(Did::Listed { anew });
            let screen = |id| Screen {
                id: id as u32,
                built_in: self.built_in == Some(id as u32),
                ..Screen::default()
            };
            let there = self.levels.len();
            (std::mem::replace(&mut self.told, there) != there)
                .then(|| (0..there).map(screen).collect())
        }

        fn read(&mut self, id: u32, once: bool) -> Option<i32> {
            self.done(if once {
                Did::ReadOnce(id)
            } else {
                Did::Read(id)
            });
            self.levels[id as usize]
        }

        fn set(&mut self, id: u32, percent: i32) -> bool {
            self.done(Did::Set(id, percent));
            if self.takes {
                self.levels[id as usize] = Some(percent);
            }
            self.takes
        }

        fn rate(&mut self, id: u32, rate: u32, keep: bool) -> bool {
            self.done(Did::Rate(id, rate, keep));
            self.takes
        }

        fn hdr(&mut self, id: u32, on: bool) -> bool {
            self.done(Did::Hdr(id, on));
            self.takes
        }

        fn off(&mut self) {
            self.done(Did::Off);
        }

        fn shown(&self) -> bool {
            let left = self.hidden.get();
            self.hidden.set(left.saturating_sub(1));
            left == 0
        }

        fn away(&mut self) -> bool {
            self.away
        }
    }

    fn set(id: u32, percent: i32, number: u64) -> Order {
        Order::Set {
            id,
            percent,
            number,
        }
    }

    #[test]
    fn wishes_go_before_reading_and_only_the_newest_of_each_is_done() {
        let (mut desk, orders) = Fake::new(&[Some(80), Some(60)]);
        let first = Did::Read(0);
        desk.during = vec![
            (first, set(0, 70, 1)),
            (first, set(1, 50, 2)),
            (first, set(0, 60, 3)),
            (Did::Read(1), set(0, 55, 4)),
            (Did::Read(1), Order::Stop),
            (Did::Read(1), set(0, 1, 5)),
        ];
        let news = desk.run(&orders);
        let expected = [
            Did::Listed { anew: false },
            Did::Read(0),
            Did::Set(1, 50),
            Did::Set(0, 60),
            Did::Read(1),
            // What was asked before the stop is done, and nothing after it.
            Did::Set(0, 55),
        ];
        assert_eq!(desk.did, expected);
        let read = |id, percent, through| News::Read {
            id,
            percent: Some(percent),
            through,
        };
        // The first one was read before any wish was known.
        assert_eq!(news[1], read(0, 80, 0));
        assert_eq!(news[4], read(1, 50, 3));
    }

    #[test]
    fn one_that_does_not_answer_is_asked_once_more_anew_and_then_only_in_passing() {
        let (mut desk, orders) = Fake::new(&[None, Some(60)]);
        let to = desk.to.clone();
        let mut news = Vec::new();
        work(&mut desk, &orders, |n| {
            if matches!(n, News::Read { id: 1, .. }) && news.len() > 2 {
                to.send(Order::Stop).unwrap();
            }
            kept(n, &mut news);
        });
        let expected = [
            Did::Listed { anew: false },
            Did::Read(0),
            Did::Read(1),
            Did::Listed { anew: true },
            Did::Read(0),
            Did::Read(1),
        ];
        assert_eq!(desk.did, expected);
        let silent = News::Read {
            id: 0,
            percent: None,
            through: 0,
        };
        assert_eq!(news.iter().filter(|n| **n == silent).count(), 1);
    }

    /// Takes [`EVERY`].
    #[test]
    fn one_that_answers_later_is_there_again() {
        let (mut desk, orders) = Fake::new(&[None, None]);
        desk.built_in = Some(1);
        let to = desk.to.clone();
        let mut news = Vec::new();
        work(&mut desk, &orders, |n| {
            if matches!(n, News::Read { .. }) {
                // The second time it is asked in passing, it is let to go on.
                to.send(set(0, 50, 1)).unwrap();
                if news.len() > 2 {
                    to.send(Order::Stop).unwrap();
                }
            }
            kept(n, &mut news);
        });
        let expected = [
            Did::Listed { anew: false },
            Did::Read(0),
            Did::Listed { anew: true },
            Did::Read(0),
            Did::Set(0, 50),
            Did::Listed { anew: false },
            Did::ReadOnce(0),
            Did::Set(0, 50),
        ];
        assert_eq!(desk.did, expected, "and a laptop's own is never asked");
        let answered = News::Read {
            id: 0,
            percent: Some(50),
            through: 1,
        };
        assert!(news.contains(&answered), "{news:?}");
    }

    #[test]
    fn that_the_person_left_is_told_after_a_while() {
        let (mut desk, orders) = Fake::new(&[Some(80)]);
        desk.away = true;
        let to = desk.to.clone();
        let began = Instant::now();
        let mut left = 0;
        work(&mut desk, &orders, |n| {
            assert!(
                began.elapsed() < Duration::from_secs(10),
                "only {left} Left events"
            );
            if n == News::Left {
                left += 1;
                assert!(began.elapsed() >= GRACE);
                if left == 2 {
                    to.send(Order::Stop).unwrap();
                }
            }
        });
        assert_eq!(left, 2);
    }

    #[test]
    fn a_wish_that_is_not_taken_is_told_and_the_monitor_read_again() {
        let (mut desk, orders) = Fake::new(&[Some(80)]);
        desk.takes = false;
        desk.during = vec![
            (Did::Read(0), set(0, 70, 1)),
            (Did::Listed { anew: true }, Order::Stop),
        ];
        let news = desk.run(&orders);
        let not_taken = News::Set {
            id: 0,
            number: 1,
            took: false,
        };
        assert_eq!(news.last(), Some(&not_taken));
        assert_eq!(desk.did.last(), Some(&Did::Listed { anew: true }));
    }

    #[test]
    fn another_way_to_drive_a_monitor_has_it_looked_at_anew() {
        let (mut desk, orders) = Fake::new(&[Some(80)]);
        desk.takes = false;
        let (rate, keep) = (60, false);
        for order in [
            Order::Rate { id: 0, rate, keep },
            Order::Hdr { id: 0, on: true },
            Order::Off,
        ] {
            desk.to.send(order).unwrap();
        }
        desk.during = vec![(Did::Read(0), Order::Stop)];
        let news = desk.run(&orders);
        let expected = [
            Did::Rate(0, 60, false),
            Did::Hdr(0, true),
            Did::Off,
            Did::Listed { anew: true },
            Did::Read(0),
        ];
        assert_eq!(desk.did, expected);
        assert!(matches!(news[0], News::Rate { took: false, .. }));
        let (id, on, took) = (0, true, false);
        assert_eq!(news[1], News::Hdr { id, on, took });
    }

    #[test]
    fn nothing_is_asked_while_the_panel_cannot_be_seen_but_wishes_are_done() {
        let (mut desk, orders) = Fake::new(&[Some(80)]);
        desk.hidden.set(2);
        desk.to.send(set(0, 30, 1)).unwrap();
        desk.during = vec![(Did::Read(0), Order::Stop)];
        let began = Instant::now();
        desk.run(&orders);
        assert!(began.elapsed() >= TICK, "it waited to be seen");
        let expected = [Did::Set(0, 30), Did::Listed { anew: false }, Did::Read(0)];
        assert_eq!(desk.did, expected);
    }

    #[test]
    fn once_it_cannot_be_seen_the_rest_is_not_read_until_it_can() {
        let (mut desk, orders) = Fake::new(&[Some(80), Some(60)]);
        desk.during = vec![(Did::Read(1), Order::Stop)];
        let hidden = desk.hidden.clone();
        let mut hide = Some(3);
        let began = Instant::now();
        work(&mut desk, &orders, |n| {
            if matches!(n, News::Read { .. }) {
                hidden.set(hide.take().unwrap_or_default());
            }
        });
        assert!(began.elapsed() >= TICK, "it waited to be seen");
        let look = Did::Listed { anew: false };
        assert_eq!(
            desk.did,
            [look, Did::Read(0), look, Did::Read(0), Did::Read(1)]
        );
    }
}
