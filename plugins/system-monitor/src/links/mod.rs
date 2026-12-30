//! What is connected, listens, or waits for data (08), without its page. It is only looked at: nothing is sent, closed or
//! kept anywhere, and an address stays an address (SM-REQ-819, 831).

pub mod hub;
#[allow(unsafe_code)]
mod sys;
pub mod table;

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use crate::hosts::{Doubt, Host};
use crate::metrics::identity::Identity;
use crate::metrics::outside::{Outside, LONG};
use crate::metrics::processes::{self, identity};
use crate::source::Lack;
pub use sys::Raw;

/// The four tables, each read by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Tcp4,
    Tcp6,
    Udp4,
    Udp6,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Tcp4, Kind::Tcp6, Kind::Udp4, Kind::Udp6];

    /// The one that is read for it.
    pub fn of(key: &Key) -> Kind {
        match (key.is_udp, key.local.address.is_ipv4()) {
            (false, true) => Kind::Tcp4,
            (false, false) => Kind::Tcp6,
            (true, true) => Kind::Udp4,
            (true, false) => Kind::Udp6,
        }
    }

    pub fn is_tcp(self) -> bool {
        matches!(self, Kind::Tcp4 | Kind::Tcp6)
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Tcp4 => "TCP IPv4",
            Kind::Tcp6 => "TCP IPv6",
            Kind::Udp4 => "UDP IPv4",
            Kind::Udp6 => "UDP IPv6",
        }
    }

    /// For a test to have it fail.
    fn key(self) -> &'static str {
        match self {
            Kind::Tcp4 => "links-tcp4",
            Kind::Tcp6 => "links-tcp6",
            Kind::Udp4 => "links-udp4",
            Kind::Udp6 => "links-udp6",
        }
    }
}

/// One of the two ends. IPv4 is before IPv6, and each by its number (SM-REQ-827).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct End {
    pub address: IpAddr,
    /// Which of its networks an address is of that there may be in several.
    pub zone: u32,
    pub port: u16,
}

impl End {
    /// As short as it is usually written, with the number of its network (SM-REQ-818).
    pub fn text(&self) -> String {
        match self.zone {
            0 => self.address.to_string(),
            zone => format!("{}%{zone}", self.address),
        }
    }

    pub fn beside_port(&self) -> String {
        format!("{}:{}", self.within(&self.text()), self.port)
    }

    /// The same with another word for the address, for what is copied.
    pub fn without_address(&self, instead: &str) -> String {
        format!("{}:{}", self.within(instead), self.port)
    }

    fn within(&self, address: &str) -> String {
        match self.address {
            IpAddr::V4(_) => address.to_owned(),
            IpAddr::V6(_) => format!("[{address}]"),
        }
    }
}

/// From where one is reached (SM-REQ-822).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    All,
    Own,
    One,
}

pub fn reach(of: &End) -> Reach {
    // One of IPv4 in an address of IPv6 is that one here too.
    match of.address.to_canonical() {
        address if address.is_unspecified() => Reach::All,
        address if address.is_loopback() => Reach::Own,
        _ => Reach::One,
    }
}

pub const LISTENS: u32 = 2;
pub const CONNECTED: u32 = 5;

/// By which one is known (SM-REQ-828). What state it is in is not among these.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key {
    pub is_udp: bool,
    pub local: End,
    pub remote: Option<End>,
    pub owner: u32,
    pub created: Option<u64>,
    /// Of several that are the same in all of this and are in different states: see [`Numbers`].
    nth: usize,
}

impl Key {
    /// The same for all that are only different in their states. Those are of one process: its number and the time are in it.
    fn of_all(&self) -> Key {
        Key {
            nth: 0,
            ..self.clone()
        }
    }
}

#[derive(Clone, Debug)]
pub struct Link {
    pub key: Key,
    pub state: Option<u32>,
    pub host: Host,
    /// So many are the same in everything (SM-EDGE-809).
    pub times: usize,
}

impl Link {
    pub fn listens(&self) -> bool {
        self.state == Some(LISTENS)
    }

    /// Where the other end is, if it has one.
    pub fn remote(&self) -> Option<&End> {
        self.key.remote.as_ref()
    }
}

/// Who runs, by number.
type Running = HashMap<u32, (Identity, Arc<Outside>)>;

/// Those who run, read once for all tables that were read just before.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Option<Known>>>);

/// What was read, and when.
type Known = (Instant, Result<Arc<Running>, Lack>);

impl Shared {
    /// Never from before `since`: one that came to an end meanwhile and gave its number away would be taken for the owner.
    fn after(&self, since: Instant) -> Result<Arc<Running>, Lack> {
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, all)) = last.as_ref().filter(|(began, _)| *began >= since) {
            return all.clone();
        }
        let began = Instant::now();
        let all = processes::now().map(|all| {
            let each = all.into_iter().map(|(raw, sequence)| {
                let name = Arc::new(Outside::new(&raw.name, LONG));
                (raw.pid, (identity(&raw, sequence), name))
            });
            Arc::new(each.collect())
        });
        *last = Some((began, all.clone()));
        all
    }
}

/// What was found of the process of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Is(Identity),
    /// It had ended before anybody could say which it was. So it is nobody that is there.
    Gone,
    /// Whoever had the number began after the connection, and one that seems older later is no more certain.
    Later,
}

/// That of each by [`Key::of_all`], as long as this window is there (SM-REQ-824).
type Confirmed = HashMap<Key, Owner>;

/// Whose it is. The number alone does not say it: the one that opened it may have ended, and another have its number. So
/// that one must have been there when it began, or be the one that was found before, whatever became of the clock. Once it
/// was seen that this is not so, it stays unsure as long as the connection is there.
fn host(key: &Key, running: Option<&Running>, before: &Confirmed) -> Host {
    if key.owner == 0 {
        return Host::None;
    }
    let unsure = |doubt| Host::Unsure(key.owner, doubt);
    let Some(running) = running else {
        return unsure(Doubt::Unread);
    };
    let Some((id, name)) = running.get(&key.owner) else {
        return unsure(Doubt::Gone);
    };
    match before.get(&key.of_all()) {
        Some(Owner::Is(before)) => {
            return match id.is(before) {
                true => Host::Of(*id, name.clone()),
                false if id.is_other(before) => unsure(Doubt::Another),
                false => unsure(Doubt::Unread),
            }
        }
        Some(Owner::Gone) => return unsure(Doubt::Another),
        Some(Owner::Later) => return unsure(Doubt::Later),
        None => {}
    }
    match id.created.zip(key.created) {
        None => unsure(Doubt::Unread),
        Some((began, own)) if began > own => unsure(Doubt::Later),
        Some(_) => Host::Of(*id, name.clone()),
    }
}

/// Whose it is now, before the person is taken there: whoever has the number then is not the one that was found before
/// unless it is the very same (SM-REQ-815).
pub fn host_now(key: &Key, before: &Identity) -> Host {
    let running = Shared::default().after(Instant::now());
    let before = Confirmed::from([(key.of_all(), Owner::Is(*before))]);
    host(key, running.ok().as_deref(), &before)
}

/// The numbers of those that are only different in their states, from one time to the next: by the key of all of them.
type Numbers = HashMap<Key, Numbered>;

struct Numbered {
    each: Vec<(Option<u32>, usize)>,
    /// Which was never given to one of these.
    next: usize,
}

impl Numbered {
    /// Those that are in these states now. Whoever is in the state that one was in before is taken for that one. A state may
    /// change, but when there were several, or are now, nobody can say which became which: then it is a new one, and what
    /// was chosen is chosen no more rather than another in its place (SM-REQ-828).
    fn go_on(&mut self, states: &[Option<u32>]) {
        let before = std::mem::take(&mut self.each);
        self.each = match (&before[..], states) {
            ([(_, nth)], [state]) => vec![(*state, *nth)],
            _ => {
                let number = |state: &Option<u32>| {
                    let same = before.iter().find(|(before, _)| before == state);
                    let nth = same.map_or(self.next, |(_, nth)| *nth);
                    self.next = self.next.max(nth + 1);
                    (*state, nth)
                };
                states.iter().map(number).collect()
            }
        };
    }
}

/// Puts those together that are the same in everything, and gives each of the others a key of its own.
fn together(is_udp: bool, all: Vec<Raw>, numbers: &mut Numbers) -> Vec<Link> {
    let mut times: HashMap<(Key, Option<u32>), usize> = HashMap::with_capacity(all.len());
    for raw in all {
        let is_listening = raw.state == Some(LISTENS);
        let key = Key {
            is_udp,
            local: raw.local,
            remote: raw.remote.filter(|_| !is_listening),
            owner: raw.owner,
            created: u64::try_from(raw.created).ok().filter(|at| *at > 0),
            nth: 0,
        };
        *times.entry((key, raw.state)).or_default() += 1;
    }
    let mut all: Vec<_> = times.into_iter().collect();
    all.sort();
    let mut before = std::mem::take(numbers);
    let mut links: Vec<Link> = Vec::with_capacity(all.len());
    for of in all.chunk_by(|((a, _), _), ((b, _), _)| a == b) {
        let key = &of[0].0 .0;
        let states: Vec<_> = of.iter().map(|((_, state), _)| *state).collect();
        let none = Numbered {
            each: Vec::new(),
            next: 0,
        };
        let mut numbered = before.remove(key).unwrap_or(none);
        numbered.go_on(&states);
        for ((state, nth), (_, times)) in numbered.each.iter().zip(of) {
            links.push(Link {
                host: Host::None,
                key: Key {
                    nth: *nth,
                    ..key.clone()
                },
                state: *state,
                times: *times,
            });
        }
        numbers.insert(key.clone(), numbered);
    }
    links
}

/// Reads one table, with who has what in it.
struct Reader {
    kind: Kind,
    shared: Shared,
    confirmed: Confirmed,
    numbers: Numbers,
}

impl Reader {
    fn new(kind: Kind, shared: Shared) -> Reader {
        Reader {
            kind,
            shared,
            confirmed: Confirmed::new(),
            numbers: Numbers::new(),
        }
    }

    fn read(&mut self) -> Result<Vec<Arc<Link>>, Lack> {
        let all = sys::read(self.kind)?;
        #[cfg(feature = "trial")]
        let all = crate::trial::links::made_up(self.kind, all);
        let links = together(!self.kind.is_tcp(), all, &mut self.numbers);
        let running = self.shared.after(Instant::now()).ok();
        Ok(self.join(links, running.as_deref()))
    }

    fn join(&mut self, links: Vec<Link>, running: Option<&Running>) -> Vec<Arc<Link>> {
        let mut confirmed = Confirmed::with_capacity(links.len());
        let links = links.into_iter().map(|mut link| {
            link.host = host(&link.key, running, &self.confirmed);
            // What was found first stays so.
            let key = link.key.of_all();
            let owner = self.confirmed.get(&key).copied().or(match &link.host {
                Host::Of(id, _) => Some(Owner::Is(*id)),
                Host::Unsure(_, Doubt::Gone) => Some(Owner::Gone),
                Host::Unsure(_, Doubt::Later) => Some(Owner::Later),
                _ => None,
            });
            if let Some(owner) = owner {
                confirmed.insert(key, owner);
            }
            Arc::new(link)
        });
        let links = links.collect();
        self.confirmed = confirmed;
        links
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::metrics::identity::Sequence;

    pub fn end(address: &str, port: u16) -> End {
        End {
            address: address.parse().unwrap(),
            zone: 0,
            port,
        }
    }

    pub fn raw(local: &str, state: Option<u32>, owner: u32, created: i64) -> Raw {
        Raw {
            local: end(local, 80),
            remote: state.map(|_| end("192.0.2.1", 443)),
            state,
            owner,
            created,
        }
    }

    /// One as the page has it, of that process.
    pub fn link(local: &str, state: Option<u32>, id: Identity) -> Arc<Link> {
        let link = together(state.is_none(), vec![raw(local, state, id.pid, 100)]);
        let mut link = link.into_iter().next().unwrap();
        let name = format!("{}.exe", id.pid);
        link.host = Host::Of(id, Arc::new(Outside::of(&name, LONG)));
        Arc::new(link)
    }

    fn running(all: &[(u32, u64, u64)]) -> Running {
        let each = all.iter().map(|(pid, created, sequence)| {
            let id = Identity {
                pid: *pid,
                created: (*created > 0).then_some(*created),
                sequence: Sequence::Known(*sequence),
            };
            let name = format!("{pid}-{sequence}.exe");
            (*pid, (id, Arc::new(Outside::of(&name, LONG))))
        });
        each.collect()
    }

    fn reader() -> Reader {
        Reader::new(Kind::Tcp4, Shared::default())
    }

    pub fn together(is_udp: bool, all: Vec<Raw>) -> Vec<Link> {
        super::together(is_udp, all, &mut Numbers::new())
    }

    fn one(reader: &mut Reader, created: i64, all: Option<&Running>) -> Host {
        let links = together(false, vec![raw("10.0.0.1", Some(2), 7, created)]);
        reader.join(links, all)[0].host.clone()
    }

    #[test]
    fn it_is_of_a_process_that_was_there_when_it_began() {
        let mut new = reader();
        let host = one(&mut new, 100, Some(&running(&[(7, 100, 1)])));
        assert_eq!(host.name().unwrap().shown(), "7-1.exe");
        for (began, created, doubt) in [
            (101, 100, Doubt::Later),
            (0, 100, Doubt::Unread),
            (50, 0, Doubt::Unread),
        ] {
            let host = one(&mut reader(), created, Some(&running(&[(7, began, 1)])));
            assert!(matches!(host, Host::Unsure(7, d) if d == doubt), "{host:?}");
        }
        let host = one(&mut reader(), 100, Some(&running(&[(8, 1, 1)])));
        assert!(matches!(host, Host::Unsure(7, Doubt::Gone)));
        let host = one(&mut reader(), 100, None);
        assert!(matches!(host, Host::Unsure(7, Doubt::Unread)));
    }

    /// Also when the clock was put back, and the other one seems to have been there before (SM-EDGE-805).
    #[test]
    fn whoever_has_the_number_next_is_never_taken_for_the_owner() {
        let mut own = reader();
        assert!(one(&mut own, 100, Some(&running(&[(7, 90, 1)])))
            .id()
            .is_some());
        // It has ended, and then its number is another's.
        assert!(one(&mut own, 100, Some(&running(&[]))).id().is_none());
        for _ in 0..2 {
            let host = one(&mut own, 100, Some(&running(&[(7, 10, 2)])));
            assert!(matches!(host, Host::Unsure(7, Doubt::Another)), "{host:?}");
        }
        // Nor when it could not be read for a while.
        assert!(one(&mut own, 100, None).id().is_none());
        let host = one(&mut own, 100, Some(&running(&[(7, 10, 2)])));
        assert!(matches!(host, Host::Unsure(7, Doubt::Another)));
        let host = one(&mut own, 100, Some(&running(&[(7, 90, 1)])));
        assert_eq!(host.name().unwrap().shown(), "7-1.exe", "it is the first");
        // Of another one of the same ends nothing is known.
        assert!(one(&mut own, 200, Some(&running(&[(7, 190, 2)])))
            .id()
            .is_some());
    }

    /// SM-SAFE-05: it had ended before this tool looked for the first time, and then the clock was put back.
    #[test]
    fn whoever_was_not_there_at_first_is_not_the_owner_later() {
        let mut own = reader();
        let host = one(&mut own, 100, Some(&running(&[])));
        assert!(matches!(host, Host::Unsure(7, Doubt::Gone)));
        for _ in 0..2 {
            let host = one(&mut own, 100, Some(&running(&[(7, 10, 2)])));
            assert!(matches!(host, Host::Unsure(7, Doubt::Another)), "{host:?}");
        }
        let mut own = reader();
        for began in [101, 10] {
            let host = one(&mut own, 100, Some(&running(&[(7, began, 2)])));
            assert!(matches!(host, Host::Unsure(7, Doubt::Later)), "{host:?}");
        }
    }

    /// The same when there were two in different states, and nobody can say which of them is left.
    #[test]
    fn one_that_is_numbered_anew_has_the_owner_that_was_found() {
        let mut own = reader();
        let mut read = |states: &[u32], began, sequence| {
            let all = states.iter().map(|s| raw("10.0.0.1", Some(*s), 7, 100));
            let links = super::together(false, all.collect(), &mut own.numbers);
            own.join(links, Some(&running(&[(7, began, sequence)])))
        };
        assert!(read(&[5, 8], 90, 1).iter().all(|l| l.host.id().is_some()));
        let left = read(&[6], 10, 2);
        assert_eq!(left[0].key.nth, 2);
        assert!(matches!(left[0].host, Host::Unsure(7, Doubt::Another)));
    }

    /// SM-REQ-828: what is chosen is never another one, whichever of them goes or changes.
    #[test]
    fn those_with_one_key_keep_their_numbers() {
        let mut numbers = Numbers::new();
        let mut read = |states: &[u32]| -> Vec<(u32, usize)> {
            let raw = |state: &u32| raw("10.0.0.1", Some(*state), 7, 100);
            let all = states.iter().map(raw).collect();
            let links = super::together(false, all, &mut numbers);
            let each = links.iter().map(|l| (l.state.unwrap(), l.key.nth));
            each.collect()
        };
        assert_eq!(read(&[5, 8, 11]), [(5, 0), (8, 1), (11, 2)]);
        assert_eq!(read(&[8, 11]), [(8, 1), (11, 2)]);
        assert_eq!(read(&[5, 11]), [(5, 3), (11, 2)]);
        assert_eq!(read(&[11]), [(11, 2)]);
        // There is only the one, so it is the state that changed.
        assert_eq!(read(&[4]), [(4, 2)]);
        assert_eq!(read(&[3, 4]), [(3, 4), (4, 2)]);
        assert_eq!(read(&[6]), [(6, 5)], "it may have been either");
    }

    #[test]
    fn what_has_no_owner_is_of_nobody() {
        let links = together(false, vec![raw("10.0.0.1", Some(11), 0, 0)]);
        let links = reader().join(links, Some(&running(&[(0, 1, 1)])));
        assert!(matches!(links[0].host, Host::None));
    }

    #[test]
    fn those_that_are_the_same_in_everything_are_one() {
        let all = vec![
            raw("10.0.0.1", Some(5), 7, 100),
            raw("10.0.0.1", Some(5), 7, 100),
            raw("10.0.0.1", Some(11), 7, 100),
            raw("10.0.0.1", Some(5), 8, 100),
            raw("10.0.0.1", Some(5), 7, 0),
            raw("10.0.0.1", Some(5), 7, 0),
            raw("10.0.0.1", Some(5), 7, 101),
        ];
        let links = together(false, all);
        let times: usize = links.iter().map(|l| l.times).sum();
        assert_eq!((links.len(), times), (5, 7));
        let keys: std::collections::HashSet<_> = links.iter().map(|l| &l.key).collect();
        assert_eq!(keys.len(), 5);
        assert_eq!(links.iter().filter(|l| l.times == 2).count(), 2);
    }

    #[test]
    fn only_the_state_may_change() {
        let key = |state| {
            together(false, vec![raw("10.0.0.1", Some(state), 7, 100)])[0]
                .key
                .clone()
        };
        assert_eq!(key(5), key(8));
        let listens = &together(false, vec![raw("10.0.0.1", Some(2), 7, 100)])[0];
        assert_eq!(listens.remote(), None);
    }

    #[test]
    fn addresses_are_written_as_they_usually_are() {
        let text = |address: &str, zone, port| {
            End {
                zone,
                ..end(address, port)
            }
            .beside_port()
        };
        assert_eq!(text("127.0.0.1", 0, 1), "127.0.0.1:1");
        assert_eq!(text("2001:0db8:0:0:0:0:0:1", 0, 443), "[2001:db8::1]:443");
        assert_eq!(
            text("2001:db8:0:1:1:1:1:1", 0, 443),
            "[2001:db8:0:1:1:1:1:1]:443"
        );
        assert_eq!(text("2001:0:0:1:0:0:0:1", 0, 443), "[2001:0:0:1::1]:443");
        assert_eq!(text("fe80::1", 12, 65535), "[fe80::1%12]:65535");
        assert_eq!(text("::ffff:192.0.2.1", 0, 80), "[::ffff:192.0.2.1]:80");
        let end = End {
            zone: 12,
            ..end("fe80::1", 80)
        };
        assert_eq!(end.without_address("<x>"), "[<x>]:80");
    }

    #[test]
    fn from_where_it_is_reached() {
        for (address, is) in [
            ("0.0.0.0", Reach::All),
            ("::", Reach::All),
            ("127.0.0.1", Reach::Own),
            ("127.255.0.9", Reach::Own),
            ("::1", Reach::Own),
            ("10.0.0.1", Reach::One),
            ("::ffff:127.0.0.1", Reach::Own),
            ("::ffff:10.0.0.1", Reach::One),
            ("::2", Reach::One),
        ] {
            assert_eq!(reach(&end(address, 1)), is, "{address}");
        }
    }

    #[test]
    fn one_of_four_numbers_is_before_one_of_six() {
        let mut all = [
            end("::1", 1),
            end("10.0.0.2", 1),
            end("9.9.9.9", 9),
            end("10.0.0.2", 0),
        ];
        all.sort();
        let all: Vec<_> = all.iter().map(End::beside_port).collect();
        assert_eq!(all, ["9.9.9.9:9", "10.0.0.2:0", "10.0.0.2:1", "[::1]:1"]);
    }
}
