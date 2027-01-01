//! The way to a server, device by device, and where on it answers get lost.
//!
//! A packet that may go only so many steps is answered by the device where it ends, so asking with one step, two and so on
//! finds them all. Each round asks every device once, all at the same time.
//!
//! **Loss** at a device alone says nothing: many answer only when they have time, while they pass everything on. It counts
//! when it goes on to the end ([`Route::blame`]).

use std::net::{IpAddr, Ipv4Addr, TcpStream, ToSocketAddrs};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::thread;
use std::time::{Duration, Instant};

use crate::measure::{middle, within};

/// How often each device is asked, and how often when answers are lost and that does not yet tell where.
pub const ROUNDS: u32 = 10;
const LONGER: u32 = 20;
/// No way is longer.
pub const MOST: u8 = 30;
/// One round takes at least this long.
pub const PACE: Duration = Duration::from_millis(500);
const FIND: Duration = Duration::from_secs(5);
const CONNECT: Duration = Duration::from_secs(3);
/// Where the way goes when names are not found, which is when a person most wants to know: the same company's.
const NAMELESS: IpAddr = IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1));
/// Nothing on the internet is this near, in milliseconds.
const TOO_NEAR: f64 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    /// From a device on the way, with the milliseconds it took.
    Passed(IpAddr, f64),
    /// From the one that was asked for.
    Arrived(IpAddr, f64),
    None,
}

/// How this computer begins the way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Link {
    Wire,
    /// Wi-Fi.
    Air,
    /// A program makes the connection, and the way goes through its server.
    Vpn,
    #[default]
    Other,
}

/// To where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Goal {
    /// The server of the speed test, with its address when a test has just reached it.
    Own(String, Option<IpAddr>),
    /// What the person typed.
    Host(String),
}

impl Goal {
    pub fn host(&self) -> &str {
        let (Goal::Own(host, _) | Goal::Host(host)) = self;
        host
    }

    pub fn is_own(&self) -> bool {
        matches!(self, Goal::Own(..))
    }

    /// The host in `text`, which may be a whole address of a page. Only what looks like one.
    pub fn typed(text: &str) -> Option<Goal> {
        let text = text.trim();
        // Only one that it begins with: a page's address may have another in it.
        let scheme = |s: &str| {
            s.starts_with(|c: char| c.is_ascii_alphabetic())
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        };
        let rest = text.split_once("://").filter(|(before, _)| scheme(before));
        let rest = rest.map_or(text, |(_, rest)| rest);
        let host = rest.split(['/', '?', '#']).next()?;
        let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
        if let Ok(at) = host.parse::<IpAddr>() {
            return Some(Goal::Host(at.to_string()));
        }
        // With a port: `[::1]:80`, `1.1.1.1:80`.
        let host = match host.strip_prefix('[') {
            Some(six) => {
                let at = six.split_once(']')?.0.parse::<IpAddr>().ok()?;
                return Some(Goal::Host(at.to_string()));
            }
            None => host.split_once(':').map_or(host, |(host, _)| host),
        };
        let host = host.trim_end_matches('.');
        let fits = |label: &str| {
            let inner = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
            !label.is_empty() && label.chars().all(inner)
        };
        let labels: Vec<&str> = host.split('.').collect();
        let last = labels.last()?;
        let number = last.chars().all(|c| c.is_ascii_digit());
        // `1.5` is a number and no name; an address of four was one above, with its port here.
        let named = labels.len() > 1 && labels.iter().all(|l| fits(l)) && !number;
        let named = named && host.len() < 254;
        (named || host.parse::<Ipv4Addr>().is_ok()).then(|| Goal::Host(host.to_lowercase()))
    }
}

/// A device on the way.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hop {
    /// Nobody, when it never answered.
    pub who: Option<IpAddr>,
    /// The milliseconds of each answer.
    pub took: Vec<f64>,
    pub asked: u32,
}

impl Hop {
    pub fn ms(&self) -> Option<f64> {
        middle(&self.took)
    }

    pub fn lost(&self) -> u32 {
        self.asked.saturating_sub(self.took.len() as u32)
    }

    fn answers(&self) -> bool {
        !self.took.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// To the router.
    Home,
    /// To the server of a VPN.
    Vpn,
    /// From the router to the first device of the provider.
    Line,
    /// On from there.
    Far,
    /// Where nobody answers any more.
    Beyond,
}

/// A part of the way that is somebody's to repair.
#[derive(Clone, Debug, PartialEq)]
pub struct Stretch {
    pub kind: Kind,
    /// Which devices are on it. The last is where it ends.
    pub hops: Range<usize>,
    /// How much longer an answer takes because of it. None when nobody on it answers.
    pub ms: Option<f64>,
}

/// Where answers get lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blame {
    /// Nowhere, or so few that it is nothing.
    Nobody,
    /// On this stretch, and first at this device.
    Here { stretch: usize, hop: usize },
    /// Somewhere.
    Unsure,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub at: IpAddr,
    pub link: Link,
    /// Whether names are found. Otherwise this is the way to [`NAMELESS`].
    pub names: bool,
    /// As far as one answered.
    pub hops: Vec<Hop>,
    /// The last of them is where it was to go.
    pub arrived: bool,
    /// It did not arrive, and still a connection can be made: only these questions are not answered.
    pub open: bool,
    /// Rounds done, and how many there are to be.
    pub round: u32,
    pub rounds: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    /// No server has this name.
    Unknown,
    /// A program on this computer answers in the place of the server.
    Proxy,
    Stopped,
}

/// How the network is asked. The tests have their own.
pub trait Net: Sync {
    fn find(&self, host: &str) -> Option<IpAddr>;
    fn link(&self, to: IpAddr) -> Link;
    fn ask(&self, to: IpAddr, steps: u8) -> Answer;
    /// Whether the speed test's server, or the one in its place, takes a connection.
    fn open(&self, to: IpAddr) -> bool;
}

pub struct Real;

impl Net for Real {
    fn find(&self, host: &str) -> Option<IpAddr> {
        let host = (host.to_string(), 0);
        // In the order Windows would use them: one that this computer cannot reach is not the first.
        let find = move || Some(host.to_socket_addrs().ok()?.next()?.ip());
        within(FIND, find).flatten()
    }

    fn link(&self, to: IpAddr) -> Link {
        crate::ping::link(to)
    }

    fn ask(&self, to: IpAddr, steps: u8) -> Answer {
        crate::ping::ask(to, steps)
    }

    fn open(&self, to: IpAddr) -> bool {
        TcpStream::connect_timeout(&(to, 443).into(), CONNECT).is_ok()
    }
}

/// Goes the way to `goal`. `tell` hears of it after each round.
pub fn run(
    net: &impl Net,
    goal: &Goal,
    pace: Duration,
    stop: &AtomicBool,
    mut tell: impl FnMut(&Route),
) -> Result<Route, Fail> {
    let wanted = || (!stop.load(Relaxed)).then_some(()).ok_or(Fail::Stopped);
    wanted()?;
    let found = match goal.host().parse() {
        Ok(at) => Some(at),
        Err(_) => net.find(goal.host()),
    };
    let at = match (goal, found) {
        (_, Some(at)) if is_made_up(at) => return Err(Fail::Proxy),
        // The same one that the test was with.
        (Goal::Own(_, Some(at)), Some(_)) => *at,
        (_, Some(at)) => at,
        (Goal::Own(..), None) => NAMELESS,
        (Goal::Host(_), None) => return Err(Fail::Unknown),
    };
    let mut rounds: Vec<Vec<Answer>> = Vec::new();
    let mut steps = MOST;
    let mut route = Route {
        at,
        link: net.link(at),
        names: found.is_some(),
        hops: Vec::new(),
        arrived: false,
        open: false,
        round: 0,
        rounds: ROUNDS,
    };
    while route.round < route.rounds {
        wanted()?;
        let next = Instant::now() + pace;
        let answers: Vec<Answer> = thread::scope(|threads| {
            let ask = |steps| threads.spawn(move || net.ask(at, steps));
            let asked: Vec<_> = (1..=steps).map(ask).collect();
            let none = |_| Answer::None;
            asked
                .into_iter()
                .map(|a| a.join().unwrap_or_else(none))
                .collect()
        });
        wanted()?;
        rounds.push(answers);
        (route.hops, route.arrived) = devices(&rounds);
        steps = next_steps(&rounds, steps);
        if is_near(&route) {
            return Err(Fail::Proxy);
        }
        route.round += 1;
        if route.round == route.rounds && route.blame() == Blame::Unsure {
            route.rounds = LONGER;
        }
        tell(&route);
        if route.round < route.rounds {
            thread::sleep(next.saturating_duration_since(Instant::now()));
        }
    }
    if !route.arrived && goal.is_own() {
        route.open = net.open(at);
        wanted()?;
    }
    Ok(route)
}

/// Where a round arrived, if it did.
fn arrival(round: &[Answer]) -> Option<usize> {
    round.iter().position(|a| matches!(a, Answer::Arrived(..)))
}

fn passed(round: &[Answer], from: usize) -> bool {
    let after = round.iter().skip(from);
    after.into_iter().any(|a| matches!(a, Answer::Passed(..)))
}

/// How far the next round asks: to the end, or as far as a way can be when that is not known or has moved on.
fn next_steps(rounds: &[Vec<Answer>], steps: u8) -> u8 {
    let Some(last) = rounds.last() else {
        return steps;
    };
    match arrival(last) {
        Some(end) => end as u8 + 1,
        None if passed(last, usize::from(steps) - 1) => MOST,
        None => steps,
    }
}

/// What all rounds together say of each device, as far as one answered, and whether the last of them is the end.
///
/// The way may get longer or shorter meanwhile. So the end is counted by itself, wherever it was, and a round in which a
/// device stood in its place, with nothing asked beyond that, does not count for it.
fn devices(rounds: &[Vec<Answer>]) -> (Vec<Hop>, bool) {
    let end = rounds.iter().rev().find_map(|round| arrival(round));
    let on_the_way = |n: usize| {
        let mut hop = Hop::default();
        for round in rounds {
            // Asked this far, and not at the end yet.
            if n >= arrival(round).unwrap_or(round.len()) {
                continue;
            }
            hop.asked += 1;
            if let Answer::Passed(who, ms) = round[n] {
                hop.who.get_or_insert(who);
                hop.took.push(ms);
            }
        }
        hop
    };
    let mut hops: Vec<Hop> = (0..end.unwrap_or(MOST.into())).map(on_the_way).collect();
    if end.is_none() {
        let known = hops.iter().rposition(Hop::answers).map_or(0, |n| n + 1);
        hops.truncate(known);
        return (hops, false);
    }
    let mut last = Hop::default();
    for round in rounds {
        match arrival(round).map(|n| round[n]) {
            Some(Answer::Arrived(who, ms)) => {
                last.who = Some(who);
                last.took.push(ms);
            }
            _ if passed(round, round.len() - 1) => continue,
            _ => {}
        }
        last.asked += 1;
    }
    hops.push(last);
    (hops, true)
}

/// The addresses that a proxy gives to names, to see what is sent to them.
fn is_made_up(at: IpAddr) -> bool {
    matches!(at, IpAddr::V4(at) if at.octets()[0] == 198 && at.octets()[1] & 0xfe == 18)
}

/// One of the internet, in a single step and in no time.
fn is_near(route: &Route) -> bool {
    let public = matches!(route.at, IpAddr::V4(at) if !is_private(at) && !at.is_loopback());
    let near = |hop: &Hop| hop.ms().is_some_and(|ms| ms < TOO_NEAR);
    public && route.arrived && route.hops.len() == 1 && near(&route.hops[0])
}

fn is_private(at: Ipv4Addr) -> bool {
    at.is_private() || at.is_link_local()
}

impl Route {
    /// How many devices, from the first, are at home. The provider may use private addresses too, so only the first may
    /// have any of them.
    fn at_home(&self) -> usize {
        let Some(first) = self.hops.first() else {
            return 0;
        };
        let home = match first.who {
            Some(IpAddr::V4(at)) => is_private(at) || at.is_loopback(),
            // A router has one of the internet there.
            Some(IpAddr::V6(_)) | None => true,
        };
        if !home {
            return 0;
        }
        let more =
            |hop: &&Hop| matches!(hop.who, Some(IpAddr::V4(at)) if at.octets()[..2] == [192, 168]);
        1 + self.hops[1..].iter().take_while(more).count()
    }

    /// The way in parts, in their order.
    pub fn stretches(&self) -> Vec<Stretch> {
        let all = self.hops.len();
        let mut parts = Vec::new();
        let mut from = 0;
        let mut add = |kind, to: usize| {
            if to > from {
                parts.push((kind, from..to));
                from = to;
            }
        };
        let home = if self.link == Link::Vpn {
            add(Kind::Vpn, all.min(1));
            all
        } else {
            let home = self.at_home();
            add(Kind::Home, home);
            home
        };
        let next = (home..all).find(|n| self.hops[*n].answers());
        if let Some(next) = next {
            // When nobody but the end answers, it is not known whose the devices before it are.
            if next == home || next + 1 < all || !self.arrived {
                add(Kind::Line, next + 1);
            }
        }
        add(Kind::Far, all);
        if !self.arrived {
            parts.push((Kind::Beyond, all..all));
        }
        let mut before = 0.0;
        let stretch = |(kind, hops): (Kind, Range<usize>)| {
            let last = hops.clone().rev().find(|n| self.hops[*n].answers());
            let ms = last.and_then(|n| self.reached(n)).map(|ms| {
                let own = ms - before;
                before = ms;
                own
            });
            Stretch { kind, hops, ms }
        };
        parts.into_iter().map(stretch).collect()
    }

    /// How long it takes to this device. One after it that answers sooner shows that this one was only slow to answer.
    fn reached(&self, hop: usize) -> Option<f64> {
        let after = self.hops[hop..].iter().filter_map(Hop::ms);
        after.min_by(f64::total_cmp)
    }

    /// Where the loss begins that goes on to the end.
    ///
    /// Every device that answers is a place where it may begin: before it all is well, and from it on all lose about the
    /// same. What each of them lost says how likely each place is. A device that loses for reasons of its own is possible
    /// on either side.
    pub fn blame(&self) -> Blame {
        let answering: Vec<usize> = (0..self.hops.len())
            .filter(|n| self.hops[*n].answers())
            .collect();
        let few = |hop: &Hop| hop.lost() * 10 <= hop.asked;
        if self.hops.last().is_none_or(few) {
            return Blame::Nobody;
        }
        let likely = |from: usize| -> f64 {
            let after = || answering.iter().filter(|n| **n >= from);
            let sum = |of: fn(&Hop) -> u32| after().map(|n| of(&self.hops[*n])).sum::<u32>();
            let rate = f64::from(sum(Hop::lost)) / f64::from(sum(|hop| hop.asked));
            let each = answering.iter().map(|n| {
                let hop = &self.hops[*n];
                let rate = if *n < from { WELL } else { rate.max(WELL) };
                chance(hop.lost(), hop.asked, rate)
            });
            each.product()
        };
        let stretches = self.stretches();
        // No stretch is more likely for having more devices.
        let of = |stretch: &Stretch| {
            let here = answering.iter().filter(|n| stretch.hops.contains(n));
            let here: Vec<(usize, f64)> = here.map(|n| (*n, likely(*n))).collect();
            let sum: f64 = here.iter().map(|(_, l)| l).sum();
            let first = here.iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|h| h.0);
            (sum / here.len().max(1) as f64, first)
        };
        let of: Vec<_> = stretches.iter().map(of).collect();
        let all: f64 = of.iter().map(|(l, _)| l).sum();
        let most = of
            .iter()
            .enumerate()
            .max_by(|a, b| a.1 .0.total_cmp(&b.1 .0));
        let sure = most.filter(|(_, (l, _))| l / all >= SURE);
        match sure {
            Some((stretch, (_, Some(hop)))) => {
                let hop = *hop;
                let after = answering.iter().filter(|n| **n > hop).count();
                // The last one that answers may lose for reasons of its own, when it is not the end.
                let enough = self.arrived || after >= ENOUGH;
                // Where nobody answers, all may be well or not.
                let before = stretches[..stretch].last().map(|s| s.hops.end - 1);
                let seen = match before {
                    Some(before) => self.hops[before].answers(),
                    None => hop == 0 || stretches[stretch].kind == Kind::Home,
                };
                match (enough, seen) {
                    (false, _) => Blame::Nobody,
                    (true, false) => Blame::Unsure,
                    (true, true) => Blame::Here { stretch, hop },
                }
            }
            _ if self.arrived => Blame::Unsure,
            _ => Blame::Nobody,
        }
    }
}

/// So many devices after one that loses, where the end does not answer, and it is not only they that do not.
const ENOUGH: usize = 2;
/// What is lost where all is well.
const WELL: f64 = 0.01;
/// How often a device loses answers for reasons of its own, from none to all.
const ODD: f64 = 0.03;
/// From here on it is said.
const SURE: f64 = 0.8;

/// How likely it is to lose so many of so many.
fn chance(lost: u32, asked: u32, rate: f64) -> f64 {
    let ways: f64 = (0..lost)
        .map(|n| f64::from(asked - n) / f64::from(n + 1))
        .product();
    let fits = ways * rate.powi(lost as i32) * (1.0 - rate).powi((asked - lost) as i32);
    (1.0 - ODD) * fits + ODD / f64::from(asked + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;
    use std::sync::Mutex;

    pub fn hop(who: &str, ms: f64, lost: u32) -> Hop {
        Hop {
            who: who.parse().ok(),
            took: vec![ms; (ROUNDS - lost) as usize],
            asked: ROUNDS,
        }
    }

    fn silent() -> Hop {
        Hop {
            asked: ROUNDS,
            ..Hop::default()
        }
    }

    fn route(hops: Vec<Hop>) -> Route {
        Route {
            at: hops
                .last()
                .and_then(|h| h.who)
                .unwrap_or(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1))),
            link: Link::Wire,
            names: true,
            hops,
            arrived: true,
            open: false,
            round: ROUNDS,
            rounds: ROUNDS,
        }
    }

    /// The usual way, with what each device loses. The fourth never answers.
    fn usual(lost: [u32; 5]) -> Route {
        let [home, line, near, far, end] = lost;
        route(vec![
            hop("192.168.1.1", 0.7, home),
            hop("203.0.113.1", 2.0, line),
            hop("203.0.113.38", 2.1, near),
            silent(),
            hop("198.51.100.9", 6.0, far),
            hop("192.0.2.80", 5.1, end),
        ])
    }

    fn here(route: &Route) -> Option<(Kind, usize)> {
        match route.blame() {
            Blame::Here { stretch, hop } => Some((route.stretches()[stretch].kind, hop)),
            _ => None,
        }
    }

    #[test]
    fn what_is_typed_is_an_address_or_nothing() {
        let host = |text: &str| Goal::typed(text).map(|goal| goal.host().to_string());
        for (text, wanted) in [
            (" github.com ", "github.com"),
            ("https://GitHub.com/a/b?c#d", "github.com"),
            ("http://me:word@example.com:8080/", "example.com"),
            ("1.1.1.1", "1.1.1.1"),
            ("1.1.1.1:27015", "1.1.1.1"),
            ("2001:db8::1", "2001:db8::1"),
            ("http://[2001:db8::1]:80/", "2001:db8::1"),
            ("example.com.", "example.com"),
            ("com.example.app://target.example/path", "target.example"),
            ("git+ssh-2://target.example", "target.example"),
            ("example.com/?next=https://other.example", "example.com"),
            (
                "https://example.com/?next=http://other.example/",
                "example.com",
            ),
        ] {
            assert_eq!(host(text).as_deref(), Some(wanted), "{text}");
        }
        for text in [
            "", " ", "x", "300", "1.5", "a b.com", "..", "a..b", "网速", "1.1.1", "[x]", "/", "a.1",
        ] {
            assert_eq!(host(text), None, "{text}");
        }
    }

    #[test]
    fn the_way_is_in_parts() {
        let parts = |route: &Route| -> Vec<(Kind, Range<usize>)> {
            let parts = route.stretches().into_iter();
            parts.map(|s| (s.kind, s.hops)).collect()
        };
        let (home, line, far) = (Kind::Home, Kind::Line, Kind::Far);
        let usual = usual([0; 5]);
        assert_eq!(parts(&usual), [(home, 0..1), (line, 1..2), (far, 2..6)]);
        // The device that is slow to answer does not make the way longer.
        let ms = usual.stretches().iter().map(|s| s.ms).collect::<Vec<_>>();
        let whole: f64 = ms.iter().flatten().sum();
        assert!((whole - 5.1).abs() < 1e-9, "{ms:?}");
        // Two routers at home; the provider has private addresses too, and its first does not answer.
        let more = route(vec![
            hop("192.168.1.1", 0.7, 0),
            hop("192.168.0.1", 1.0, 0),
            silent(),
            hop("10.1.1.1", 2.0, 0),
            hop("192.0.2.80", 5.0, 0),
        ]);
        assert_eq!(parts(&more), [(home, 0..2), (line, 2..4), (far, 4..5)]);
        // Without a router.
        let direct = route(vec![hop("203.0.113.1", 2.0, 0), hop("192.0.2.80", 5.0, 0)]);
        assert_eq!(parts(&direct), [(line, 0..1), (far, 1..2)]);
        // Nobody says whose the ones in between are.
        let mute = route(vec![
            hop("192.168.1.1", 0.7, 0),
            silent(),
            silent(),
            hop("192.0.2.80", 5.0, 0),
        ]);
        assert_eq!(parts(&mute), [(home, 0..1), (far, 1..4)]);
        let near = route(vec![hop("192.168.1.9", 0.7, 0)]);
        assert_eq!(parts(&near), [(home, 0..1)]);
        let vpn = Route {
            link: Link::Vpn,
            ..more.clone()
        };
        assert_eq!(parts(&vpn), [(Kind::Vpn, 0..1), (far, 1..5)]);
        let short = Route {
            arrived: false,
            ..route(vec![hop("192.168.1.1", 0.7, 0)])
        };
        assert_eq!(parts(&short), [(home, 0..1), (Kind::Beyond, 1..1)]);
    }

    #[test]
    fn only_loss_that_goes_on_to_the_end_counts() {
        assert_eq!(usual([0; 5]).blame(), Blame::Nobody);
        // The router and one on the way have better things to do.
        assert_eq!(usual([6, 0, 0, 0, 0]).blame(), Blame::Nobody);
        assert_eq!(usual([0, 0, 0, 9, 1]).blame(), Blame::Nobody);
        assert_eq!(here(&usual([3, 3, 4, 2, 3])), Some((Kind::Home, 0)));
        assert_eq!(here(&usual([0, 4, 3, 5, 4])), Some((Kind::Line, 1)));
        // One that loses less by chance does not take the blame away from before it.
        assert_eq!(here(&usual([4, 3, 1, 4, 3])), Some((Kind::Home, 0)));
        assert_eq!(here(&usual([0, 0, 0, 4, 4])).unwrap().0, Kind::Far);
        // The router loses for reasons of its own, and the line for others.
        assert_eq!(here(&usual([0, 5, 9, 4, 5])), Some((Kind::Line, 1)));
        assert_eq!(usual([1, 2, 1, 2, 2]).blame(), Blame::Unsure);
    }

    #[test]
    fn what_was_not_seen_is_not_taken_for_well() {
        let hidden = |hops: &[usize]| {
            let mut route = usual([0, 4, 4, 4, 4]);
            for hop in hops {
                route.hops[*hop] = silent();
            }
            route.blame()
        };
        // The router does not say whether it is at home already.
        assert_eq!(hidden(&[0]), Blame::Unsure);
        assert_eq!(hidden(&[0, 1, 2, 4]), Blame::Unsure);
        assert!(matches!(hidden(&[1, 2, 4]), Blame::Here { hop: 5, .. }));
    }

    #[test]
    fn a_way_that_gets_longer_is_followed() {
        // It arrives in three steps, then in four. The end is never lost, or not any more after the first round.
        fn longer(steps: u8, round: u32) -> Answer {
            match (steps, round) {
                (1, _) => Answer::Passed(ROUTER, 0.5),
                (3, 0) => Answer::Arrived(END, 5.0),
                (2 | 3, _) => Answer::Passed(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 1)), 2.0),
                _ => Answer::Arrived(END, 5.0),
            }
        }
        let route = go(&told(longer), &own()).0.unwrap();
        assert!(route.arrived && route.hops.len() == 4);
        let end = &route.hops[3];
        // The round that stopped short of it does not count.
        assert_eq!((end.who, end.asked, end.lost()), (Some(END), ROUNDS - 1, 0));
        assert_eq!((route.hops[2].asked, route.hops[2].lost()), (ROUNDS - 1, 0));
        // It is gone for good: what others answer in its place is not its answer.
        let gone = |steps, round| match longer(steps, round) {
            Answer::Arrived(..) if round > 0 => Answer::None,
            other => other,
        };
        let route = go(&told(gone), &own()).0.unwrap();
        let end = route.hops.last().unwrap();
        assert_eq!((end.took.len(), end.who), (1, Some(END)));
        assert!(end.lost() >= ROUNDS - 2 && route.blame() != Blame::Nobody);
        // And one that gets shorter.
        let shorter = |steps, round| match steps {
            1 => Answer::Passed(ROUTER, 0.5),
            2 | 3 if round == 0 => Answer::None,
            _ => Answer::Arrived(END, 5.0),
        };
        let route = go(&told(shorter), &own()).0.unwrap();
        assert_eq!((route.hops.len(), route.hops[1].lost()), (2, 0));
        // At first it was longer than anybody asks.
        let endless = |steps, round| match steps {
            1 => Answer::Passed(ROUTER, 0.5),
            _ if round < 4 => Answer::Passed(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 1)), 2.0),
            2 => Answer::Passed(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 1)), 2.0),
            _ => Answer::Arrived(END, 5.0),
        };
        let route = go(&told(endless), &own()).0.unwrap();
        let end = &route.hops[2];
        assert_eq!((end.asked, end.lost()), (ROUNDS - 4, 0));
    }

    #[test]
    fn where_the_end_does_not_answer_the_loss_before_it_still_counts() {
        let short = |lost| {
            let mut route = usual(lost);
            route.hops.truncate(5);
            route.arrived = false;
            route
        };
        assert_eq!(here(&short([3, 3, 4, 3, 0])), Some((Kind::Home, 0)));
        // The last one may just be busy.
        assert_eq!(short([0, 0, 0, 5, 0]).blame(), Blame::Nobody);
    }

    /// The chance that it is said of the wrong stretch, when the line really loses that much from some place on.
    #[test]
    fn the_wrong_one_is_seldom_blamed() {
        let mut seed = 11_u64;
        let mut lose = |rate: f64| {
            let once = |_: &u32| {
                seed = seed * 48271 % 2_147_483_647;
                (seed as f64 / 2_147_483_647.0) < rate
            };
            (0..ROUNDS).filter(once).count() as u32
        };
        let (mut right, mut wrong) = (0, 0);
        for n in 0..3000 {
            let from = [0, 1, 3][n % 3];
            let lost = [0, 1, 2, 3, 4].map(|n| if n < from { 0 } else { lose(0.3) });
            let route = usual(lost);
            match here(&route) {
                Some((_, hop)) if (hop == 0, hop == 1) == (from == 0, from == 1) => right += 1,
                Some(_) => wrong += 1,
                None => {}
            }
        }
        println!("right {right}, wrong {wrong}, of 3000");
        assert!(wrong * 20 < right && right > 2000);
    }

    /// A network that answers as it is told.
    struct Told {
        found: Option<IpAddr>,
        open: bool,
        answer: fn(u8, u32) -> Answer,
        asked: Mutex<Vec<(IpAddr, u8)>>,
        /// The rounds that are over.
        round: AtomicU32,
    }

    impl Net for Told {
        fn find(&self, _: &str) -> Option<IpAddr> {
            self.found
        }
        fn link(&self, _: IpAddr) -> Link {
            Link::Air
        }
        fn ask(&self, to: IpAddr, steps: u8) -> Answer {
            self.asked.lock().unwrap().push((to, steps));
            let round = self.round.load(Relaxed);
            (self.answer)(steps, round)
        }
        fn open(&self, _: IpAddr) -> bool {
            self.open
        }
    }

    const END: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 80));
    const ROUTER: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1));

    fn told(answer: fn(u8, u32) -> Answer) -> Told {
        Told {
            found: Some(END),
            open: false,
            answer,
            asked: Mutex::default(),
            round: AtomicU32::new(0),
        }
    }

    fn well(steps: u8, _: u32) -> Answer {
        match steps {
            1 => Answer::Passed(ROUTER, 0.5),
            2 => Answer::None,
            _ => Answer::Arrived(END, 5.0),
        }
    }

    fn go(net: &Told, goal: &Goal) -> (Result<Route, Fail>, Vec<u32>) {
        let mut rounds = Vec::new();
        let never = AtomicBool::new(false);
        net.round.store(0, Relaxed);
        let tell = |route: &Route| {
            rounds.push(route.round);
            net.round.store(route.round, Relaxed);
        };
        let result = run(net, goal, Duration::ZERO, &never, tell);
        (result, rounds)
    }

    fn own() -> Goal {
        Goal::Own("speed.example".into(), None)
    }

    #[test]
    fn each_device_is_asked_as_often_and_none_after_the_end() {
        let net = told(well);
        let (route, rounds) = go(&net, &own());
        let route = route.unwrap();
        assert_eq!(rounds, (1..=ROUNDS).collect::<Vec<_>>());
        assert!(route.arrived && route.names && route.at == END && route.link == Link::Air);
        let lost = route.hops.iter().map(Hop::lost).collect::<Vec<_>>();
        assert_eq!(lost, [0, ROUNDS, 0]);
        assert_eq!(route.hops[2].ms(), Some(5.0));
        // Once as far as a way can be, then as far as it is.
        let asked = net.asked.lock().unwrap().len() as u32;
        assert_eq!(asked, u32::from(MOST) + 3 * (ROUNDS - 1));
    }

    #[test]
    fn it_goes_on_when_it_is_not_sure() {
        // All lose two in ten, and the router only one.
        let net = told(|steps, round| match (steps, round % 10) {
            (1, 3) | (2.., 4 | 5) => Answer::None,
            (1, _) => Answer::Passed(ROUTER, 0.5),
            _ => Answer::Arrived(END, 5.0),
        });
        let (route, rounds) = go(&net, &own());
        assert_eq!(
            (rounds.len() as u32, route.unwrap().rounds),
            (LONGER, LONGER)
        );
    }

    #[test]
    fn a_name_that_is_not_found_ends_it_but_not_for_the_own_server() {
        let net = Told {
            found: None,
            ..told(well)
        };
        let goal = Goal::Host("no.example".into());
        assert_eq!(go(&net, &goal).0, Err(Fail::Unknown));
        assert!(net.asked.lock().unwrap().is_empty());
        let route = go(&net, &own()).0.unwrap();
        assert_eq!((route.names, route.at), (false, NAMELESS));
        // An address needs no name.
        let goal = Goal::Host("192.0.2.80".into());
        assert_eq!(go(&net, &goal).0.unwrap().at, END);
    }

    #[test]
    fn a_proxy_that_answers_itself_is_not_taken_for_the_server() {
        let net = Told {
            found: Some("198.19.0.7".parse().unwrap()),
            ..told(well)
        };
        assert_eq!(go(&net, &own()).0, Err(Fail::Proxy));
        assert!(net.asked.lock().unwrap().is_empty());
        let near = |_, _| Answer::Arrived(END, 0.2);
        assert_eq!(go(&told(near), &own()).0, Err(Fail::Proxy));
        // One at home is as near.
        let goal = Goal::Host("192.168.1.1".into());
        let home = |_, _| Answer::Arrived(ROUTER, 0.2);
        assert_eq!(go(&told(home), &goal).0.unwrap().hops.len(), 1);
    }

    #[test]
    fn where_it_ends_is_told_and_whether_a_connection_can_be_made() {
        let dead = |steps, _| match steps {
            1 => Answer::Passed(ROUTER, 0.5),
            _ => Answer::None,
        };
        for open in [false, true] {
            let net = Told { open, ..told(dead) };
            let route = go(&net, &own()).0.unwrap();
            assert_eq!((route.arrived, route.hops.len()), (false, 1));
            assert_eq!(route.open, open);
            // Nobody asked for a connection to this one.
            let goal = Goal::Host("192.0.2.80".into());
            assert!(!go(&net, &goal).0.unwrap().open);
        }
    }

    #[test]
    fn it_can_be_stopped() {
        let net = told(well);
        let stop = AtomicBool::new(false);
        let tell = |_: &Route| stop.store(true, Relaxed);
        let result = run(&net, &own(), Duration::ZERO, &stop, tell);
        assert_eq!(result, Err(Fail::Stopped));
        assert_eq!(net.asked.lock().unwrap().len(), usize::from(MOST));
    }

    /// This computer, which answers itself: no rights and no internet are needed.
    #[test]
    fn windows_answers() {
        for at in ["127.0.0.1", "::1"] {
            let at: IpAddr = at.parse().unwrap();
            match Real.ask(at, 1) {
                Answer::Arrived(who, ms) => assert!(who == at && ms < 1000.0),
                other => panic!("{at}: {other:?}"),
            }
        }
    }
}
