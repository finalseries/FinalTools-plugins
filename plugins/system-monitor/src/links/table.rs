//! The rows of the page of connections: what is in their cells, and where that puts them in the order.

use std::cmp::Reverse;
use std::sync::Arc;

use super::{reach, End, Key, Kind, Link, Reach};
use crate::flows::groups::{total, Name};
use crate::flows::speed;
use crate::hosts::Host;
use crate::listing::{self, Listable};
use crate::metrics::identity::{Identity, Sequence};
use crate::performance::units::bytes_a_second;
use crate::processes::field::{created_at, Cell, Part, State as Lacking};
use crate::processes::search::Query as Text;
use crate::services::table::odd;
use crate::source::{Lack, Shown};
use crate::words::{self, Word};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    Process,
    Pid,
    Protocol,
    Local,
    Remote,
    State,
    Received,
    Sent,
    /// Both together: by this alone they are in order, and it is nowhere to be seen.
    Speed,
    // Only of the one that is looked at closer.
    LocalAddress,
    LocalPort,
    Reach,
    RemoteAddress,
    RemotePort,
    Created,
    Owner,
    Services,
}

use Field::*;

pub const COLUMNS: [Field; 8] = [Process, Pid, Protocol, Local, Remote, State, Received, Sent];

/// By what they can be in order, as the setting counts them.
pub const ORDERS: [Field; 9] = [
    Process, Pid, Protocol, Local, Remote, State, Received, Sent, Speed,
];

/// All, in the order in which they are read of one (SM-REQ-823).
pub const ALL: [Field; 14] = [
    Protocol,
    LocalAddress,
    LocalPort,
    Reach,
    RemoteAddress,
    RemotePort,
    State,
    Received,
    Sent,
    Created,
    Pid,
    Process,
    Services,
    Owner,
];

impl Field {
    pub const fn name(self) -> Word {
        match self {
            Received => words::LINK_RECEIVED,
            Sent => words::LINK_SENT,
            Speed => words::LINK_SPEED,
            Process => words::OF_HOST,
            Pid => words::OF_PID,
            Protocol => words::LINK_PROTOCOL,
            Local => words::LINK_LOCAL,
            Remote => words::LINK_REMOTE,
            State => words::LINK_STATE,
            LocalAddress => words::LINK_LOCAL_ADDRESS,
            LocalPort => words::LINK_LOCAL_PORT,
            Reach => words::LINK_REACH,
            RemoteAddress => words::LINK_REMOTE_ADDRESS,
            RemotePort => words::LINK_REMOTE_PORT,
            Created => words::LINK_CREATED,
            Owner => words::LINK_OWNER,
            Services => words::LINK_SERVICES,
        }
    }

    /// Its name among the controls, and in the settings.
    pub fn key(self) -> &'static str {
        match self {
            Received => "received",
            Sent => "sent",
            Speed => "speed",
            Process => "process",
            Pid => "pid",
            Protocol => "protocol",
            Local => "local",
            Remote => "remote",
            State => "state",
            LocalAddress => "local-address",
            LocalPort => "local-port",
            Reach => "reach",
            RemoteAddress => "remote-address",
            RemotePort => "remote-port",
            Created => "created",
            Owner => "owner",
            Services => "services",
        }
    }

    /// Nothing of it is copied but by what is for that alone (SM-REQ-838).
    pub fn end(self, of: &Link) -> Option<(bool, Option<&End>)> {
        match self {
            Local | LocalAddress => Some((false, Some(&of.key.local))),
            Remote | RemoteAddress => Some((true, of.remote())),
            _ => None,
        }
    }
}

/// The name of a state of TCP here, and in English.
pub fn state(of: u32) -> Option<(Word, &'static str)> {
    Some(match of {
        1 => (words::TCP_CLOSED, "CLOSED"),
        2 => (words::TCP_LISTEN, "LISTEN"),
        3 => (words::TCP_SYN_SENT, "SYN-SENT"),
        4 => (words::TCP_SYN_RECEIVED, "SYN-RECEIVED"),
        5 => (words::TCP_ESTABLISHED, "ESTABLISHED"),
        6 => (words::TCP_FIN_WAIT_1, "FIN-WAIT-1"),
        7 => (words::TCP_FIN_WAIT_2, "FIN-WAIT-2"),
        8 => (words::TCP_CLOSE_WAIT, "CLOSE-WAIT"),
        9 => (words::TCP_CLOSING, "CLOSING"),
        10 => (words::TCP_LAST_ACK, "LAST-ACK"),
        11 => (words::TCP_TIME_WAIT, "TIME-WAIT"),
        12 => (words::TCP_DELETE, "DELETE-TCB"),
        _ => return None,
    })
}

pub fn reach_word(of: Reach) -> Word {
    match of {
        self::Reach::All => words::REACH_ALL,
        self::Reach::Own => words::REACH_OWN,
        self::Reach::One => words::REACH_ONE,
    }
}

/// Whether it waits for others: only then it is of use to say from where (SM-REQ-822).
pub fn has_reach(of: &Link) -> bool {
    of.key.is_udp || of.listens()
}

/// `is_closer`: with what there is only room for where one is looked at closer. The services of its process are not of the
/// connection, and are asked for elsewhere.
pub fn cell(of: &Link, field: Field, is_closer: bool) -> Cell {
    let own = |text: String| vec![Part::Own(text.into())];
    let not = || vec![Part::State(Lacking::NotApplicable)];
    let end = |end: Option<&End>, text: fn(&End) -> String| end.map_or_else(not, |e| own(text(e)));
    let fast = |of: fn(&speed::Speed) -> f64, all: &Shown<speed::Speed>| match all {
        Shown::Value(speed) => own(bytes_a_second(of(speed)).to_string()),
        Shown::Reading => vec![Part::State(Lacking::Reading)],
        Shown::Unavailable(why) => vec![Part::State(Lacking::Unavailable(*why))],
    };
    match field {
        Received => fast(|speed| speed.received, &of.speed),
        Sent => fast(|speed| speed.sent, &of.speed),
        Speed => fast(speed::Speed::both, &of.speed),
        Process => of.host.name_cell(),
        Pid => of.host.pid_cell(),
        Protocol => own(Kind::of(&of.key).name().to_owned()),
        Local => own(of.key.local.beside_port()),
        LocalAddress => own(of.key.local.text()),
        LocalPort => own(of.key.local.port.to_string()),
        Remote => end(of.remote(), End::beside_port),
        RemoteAddress => end(of.remote(), End::text),
        RemotePort => end(of.remote(), |e| e.port.to_string()),
        Reach if has_reach(of) => vec![Part::Own(reach_word(reach(&of.key.local)).text())],
        Reach => not(),
        State => match of.state {
            None => not(),
            Some(number) => match state(number) {
                Some((word, english)) if is_closer => {
                    let english = words::BESIDE.with(&[english]);
                    vec![Part::Own(word.text()), Part::Own(english)]
                }
                Some((word, _)) => vec![Part::Own(word.text())],
                None => odd(number, is_closer),
            },
        },
        Created => {
            let at = Identity {
                pid: 0,
                created: of.key.created,
                sequence: Sequence::Unread,
            };
            match created_at(&at) {
                Shown::Value(text) => vec![Part::Own(text)],
                _ => vec![Part::State(Lacking::Unavailable(Lack::Unknown))],
            }
        }
        Services => vec![Part::State(Lacking::Reading)],
        Owner => vec![Part::Own(match &of.host {
            Host::Of(..) => words::OWNER_BY_TIME.text(),
            other => other.why_not().unwrap_or_default(),
        })],
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Only {
    /// TCP or UDP.
    pub is_udp: Option<bool>,
    /// What listens or what is connected.
    pub state: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Query {
    pub text: Option<(Text, String, Option<u16>)>,
    pub only: Only,
}

impl Query {
    /// None when nothing is looked for.
    pub fn new(text: &str, only: Only) -> Option<Query> {
        let text = text.trim_matches([' ', '\u{3000}']);
        let is_number = text.bytes().all(|b| b.is_ascii_digit());
        let port = if is_number { text.parse().ok() } else { None };
        let text = Text::new(text, false).map(|query| (query, text.to_ascii_lowercase(), port));
        (text.is_some() || only != Only::default()).then_some(Query { text, only })
    }
}

/// What puts it before another one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    Number(u64),
    Text(Arc<str>),
    End(End),
    /// As fast as that, and by the name among those that are as fast: that from A to Z although the fastest is first.
    Fast(u64, Reverse<Name>),
}

fn fast(speed: Option<speed::Speed>, of: &Link) -> Place {
    let speed = speed.map_or(0., |speed| speed.both());
    Place::Fast(speed as u64, Reverse(Name::of(of)))
}

pub type Table = listing::Table<Arc<Link>>;

impl Listable for Arc<Link> {
    type Key = Key;
    type Field = Field;
    type Order = Place;
    type Query = Query;
    type Group = Name;

    fn key(&self) -> &Key {
        &self.key
    }

    fn order(&self, by: Field) -> Option<Place> {
        Some(match by {
            Pid => Place::Number(self.host.pid()?.into()),
            Protocol => {
                let is_six = self.key.local.address.is_ipv6();
                Place::Number(u64::from(self.key.is_udp) * 2 + u64::from(is_six))
            }
            Local => Place::End(self.key.local.clone()),
            Remote => Place::End(self.remote()?.clone()),
            State => {
                let known = self.state.filter(|state| self::state(*state).is_some());
                Place::Number(known?.into())
            }
            Received => Place::Number(self.speed.value()?.received as u64),
            Sent => Place::Number(self.speed.value()?.sent as u64),
            Speed => fast(self.speed.value(), self),
            _ => {
                self.host.name()?;
                Place::Text(self.program.clone())
            }
        })
    }

    fn group(&self) -> Option<Name> {
        Some(Name::of(self))
    }

    fn order_of(all: &[&Self], by: Field) -> Option<Place> {
        let total = || total(all.iter().map(|link| &***link));
        match by {
            Received => Some(Place::Number(total()?.received as u64)),
            Sent => Some(Place::Number(total()?.sent as u64)),
            Speed => Some(fast(total(), all.first()?)),
            _ => all.first()?.order(by),
        }
    }

    fn is_found(&self, query: &Query) -> bool {
        let Only { is_udp, state } = query.only;
        if is_udp.is_some_and(|is_udp| is_udp != self.key.is_udp) {
            return false;
        }
        if state.is_some() && state != self.state {
            return false;
        }
        let Some((text, address, port)) = &query.text else {
            return true;
        };
        let ends = [Some(&self.key.local), self.remote()];
        let mut ends = ends.into_iter().flatten();
        self.host.name().is_some_and(|name| text.is_in(name))
            || text.is_number(self.host.pid())
            || ends.any(|end| Some(end.port) == *port || end.text().contains(address))
    }

    fn times(&self) -> usize {
        self.times
    }
}

/// How it is spoken of. The addresses are said, for they are what it is known by.
pub fn name_of(of: &Link) -> String {
    let text = |field| match &cell(of, field, false)[0] {
        Part::Own(text) => text.to_string(),
        _ => String::new(),
    };
    match of.remote() {
        Some(remote) => words::LINK_NAME_BOTH
            .with(&[&text(Protocol), &text(Local), &remote.beside_port()])
            .to_string(),
        None => words::LINK_NAME
            .with(&[&text(Protocol), &text(Local)])
            .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::raw;
    use super::super::tests::together;
    use super::*;
    use crate::hosts::{Doubt, Host};
    use crate::links::{CONNECTED, LISTENS};

    fn link(local: &str, state: Option<u32>) -> Arc<Link> {
        let link = together(state.is_none(), vec![raw(local, state, 7, 100)]);
        let mut link = link.into_iter().next().unwrap();
        link.host = Host::Unsure(7, Doubt::Gone);
        Arc::new(link)
    }

    fn text(of: &Link, field: Field) -> String {
        let parts = cell(of, field, true).into_iter().map(|part| match part {
            Part::Own(text) => text.to_string(),
            Part::State(state) => format!("<{}>", state.text()),
            _ => String::new(),
        });
        parts.collect()
    }

    #[test]
    fn what_has_no_other_end_says_so() {
        for of in [link("::", Some(LISTENS)), link("127.0.0.1", None)] {
            for field in [Remote, RemoteAddress, RemotePort] {
                assert_eq!(text(&of, field), "<不适用>");
            }
        }
        assert_eq!(text(&link("127.0.0.1", None), State), "<不适用>");
        assert_eq!(text(&link("127.0.0.1", None), Reach), "只限本机");
        assert_eq!(text(&link("::", Some(LISTENS)), Reach), "所有接口");
        assert_eq!(text(&link("::", Some(5)), Reach), "<不适用>");
        assert_eq!(text(&link("::", Some(5)), Remote), "192.0.2.1:443");
    }

    #[test]
    fn a_state_nobody_knows_is_said_with_its_number() {
        let of = link("::", Some(42));
        assert_eq!(text(&of, State), "<无法取得>（原始数值 42）");
        assert_eq!(of.order(State), None);
        for number in 1..=12 {
            assert!(state(number).is_some(), "{number}");
        }
    }

    #[test]
    fn it_is_found_by_its_addresses_and_whole_numbers() {
        let of = link("10.20.0.1", Some(5));
        let is = |text: &str| of.is_found(&Query::new(text, Only::default()).unwrap());
        assert!(is("20.0") && is("192.0.2.1") && is("443") && is("80") && is("7"));
        assert!(!is("44") && !is("20.0.1:80") && !is("example"));
        let six = link("2001:DB8::1", None);
        assert!(six.is_found(&Query::new("2001:DB8", Only::default()).unwrap()));
        let only = |is_udp, state| {
            let only = Only { is_udp, state };
            of.is_found(&Query::new("", only).unwrap())
        };
        assert!(only(Some(false), None) && only(None, Some(CONNECTED)));
        assert!(!only(Some(true), None) && !only(None, Some(LISTENS)));
        assert_eq!(Query::new(" ", Only::default()), None);
    }
}
