//! The connections with how fast each is, put together by whose they are or by who is at the other end.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::Arc;

use super::speed::{Now, Speed};
use super::{Part, Port, Rows};
use crate::hosts::Host;
use crate::links::{By, End, Link};
use crate::source::Shown;

/// By which those that belong together are known. Those of no certain process are after the others.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Name {
    /// As all processes of one program are called.
    Program(Arc<str>),
    Address(IpAddr, u32),
    /// It is not certain which process has this number.
    Number(u32),
    /// Of no process, as what is only still being closed.
    Nobody,
}

impl Name {
    pub fn of(link: &Link) -> Name {
        match (link.by, link.remote(), &link.host) {
            (By::Address, Some(end), _) => Name::Address(end.address, end.zone),
            (_, _, Host::Of(..)) => Name::Program(link.program.clone()),
            (_, _, Host::Unsure(pid, _)) => Name::Number(*pid),
            _ => Name::Nobody,
        }
    }
}

/// Of a port of UDP, whose rows may have the same: each shows it, but all together have it once.
#[derive(Default)]
struct Shared {
    /// Of a row without one address, which has all there is.
    whole: Option<Speed>,
    /// Of each address what it alone has.
    apart: HashMap<IpAddr, Speed>,
    near: Speed,
}

/// What they come to. None when nothing is known of any of them.
pub fn total<'a>(of: impl IntoIterator<Item = &'a Link>) -> Option<Speed> {
    let (mut all, mut ends) = (None, HashSet::new());
    let mut ports: HashMap<(Port, Option<&End>), Shared> = HashMap::new();
    for link in of {
        let Shown::Value(speed) = &link.speed else {
            continue;
        };
        let (key, all) = (&link.key, all.get_or_insert_with(Speed::default));
        if speed.both() <= 0. {
            continue;
        }
        if !key.is_udp {
            if ends.insert((key.owner, &key.local, key.remote.as_ref())) {
                all.add(*speed);
            }
            continue;
        }
        let port = (Port::of(key.owner, &key.local), key.heard.as_ref());
        let shared = ports.entry(port).or_default();
        shared.near = link.near;
        if key.local.address.is_unspecified() {
            shared.whole = Some(*speed);
        } else {
            let apart = speed.without(link.near);
            shared.apart.insert(key.local.address, apart);
        }
    }
    for shared in ports.into_values() {
        let all = all.get_or_insert_with(Speed::default);
        match shared.whole {
            Some(whole) => all.add(whole),
            None => {
                all.add(shared.near);
                shared.apart.into_values().for_each(|own| all.add(own));
            }
        }
    }
    all
}

/// Each with how fast it is. By address only those are there that have another end; and of UDP, of which Windows' table never
/// says one, there is one for each with whom there was something lately.
pub fn with_speeds(links: &[Arc<Link>], by: By, now: &Shown<Arc<Now>>) -> Vec<Arc<Link>> {
    let of = now.as_ref().value().map(|now| (now, now.tally.by_row()));
    let mut all = Vec::with_capacity(links.len());
    for link in links {
        match (&of, by, link.key.is_udp) {
            (_, By::Address, false) if link.key.remote.is_none() => {}
            (None, By::Address, true) => {}
            (Some((now, rows)), By::Address, true) => all.extend(by_others(link, now, rows)),
            (Some((now, rows)), _, _) => {
                let mut own = Link::clone(link);
                own.by = by;
                own.goes(now, rows.of(&link.key));
                all.push(Arc::new(own));
            }
            (None, _, _) => {
                let lack = now.as_ref().map(|_| Speed::default());
                match link.by == by && link.speed == lack {
                    true => all.push(link.clone()),
                    false => {
                        let mut own = Link::clone(link);
                        (own.by, own.speed) = (by, lack);
                        all.push(Arc::new(own));
                    }
                }
            }
        }
    }
    all
}

impl Link {
    fn goes(&mut self, now: &Now, part: Part) {
        self.speed = Shown::Value(now.of(part.all));
        self.near = now.of(part.near);
    }
}

fn by_others<'a>(
    link: &'a Arc<Link>,
    now: &'a Now,
    rows: &'a Rows,
) -> impl Iterator<Item = Arc<Link>> + 'a {
    rows.others(&link.key).into_iter().map(|(end, part)| {
        let mut own = Link::clone(link);
        own.by = By::Address;
        own.key.heard = Some(End::clone(end));
        own.goes(now, part);
        Arc::new(own)
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::flows::{Flow, Sums, Tally};
    use crate::hosts::Doubt;
    use crate::links::tests::{end, key};
    use crate::links::{program_of, Key};
    use crate::metrics::identity::{Identity, Sequence};
    use crate::metrics::outside::{Outside, LONG};
    use crate::source::Lack;
    use std::time::Duration;

    pub fn link(key: Key, name: Option<&str>) -> Arc<Link> {
        let id = Identity {
            pid: key.owner,
            created: Some(1),
            sequence: Sequence::Known(1),
        };
        let mut program = Arc::default();
        let host = match name {
            Some(name) => {
                let name = Outside::of(name, LONG);
                program = program_of(&name);
                Host::Of(id, Arc::new(name))
            }
            None => Host::Unsure(key.owner, Doubt::Gone),
        };
        Arc::new(Link {
            key,
            state: None,
            host,
            program,
            times: 1,
            by: By::default(),
            speed: Shown::Unavailable(Lack::Administrator),
            near: Speed::default(),
        })
    }

    /// Whether it is UDP, whose, between which two, and how much was received in a second.
    pub fn now(all: &[(bool, u32, End, End, u64)]) -> Shown<Arc<Now>> {
        let mut tally = Tally::default();
        for (is_udp, owner, local, remote, received) in all.iter().cloned() {
            let flow = Flow {
                is_udp,
                owner,
                local,
                remote,
            };
            let sums = Sums { received, sent: 0 };
            tally.outside.add(sums);
            tally.flows.insert(flow, sums);
        }
        Shown::Value(Arc::new(Now {
            tally,
            over: Duration::from_secs(1),
            at: 0,
            is_short: false,
        }))
    }

    /// As of a browser, most of whose data comes by UDP from a few servers over one port.
    #[test]
    fn with_udp_it_is_known_who_is_at_the_other_end() {
        let here = end("192.0.2.1", 50_000);
        let (one, two) = (end("198.51.100.7", 443), end("198.51.100.8", 443));
        let links = [link(key(true, 7, end("0.0.0.0", 50_000), None), Some("a"))];
        let now = now(&[
            (true, 7, here.clone(), one.clone(), 1000),
            (true, 7, here.clone(), two.clone(), 300),
            // Its process has ended meanwhile.
            (true, 8, here, end("198.51.100.9", 443), 5),
        ]);
        let mut all = with_speeds(&links, By::Address, &now);
        all.sort_by_key(|link| link.remote().cloned());
        let told = |link: &Arc<Link>| {
            let speed = link.speed.value().unwrap();
            (link.remote().unwrap().clone(), speed.received)
        };
        assert_eq!(
            all.iter().map(told).collect::<Vec<_>>(),
            [(one, 1000.), (two, 300.)]
        );
        assert_ne!(Name::of(&all[0]), Name::of(&all[1]));
        assert_ne!(all[0].key, all[1].key);

        let all = with_speeds(&links, By::Program, &now);
        assert_eq!((all.len(), all[0].remote()), (1, None));
        assert_eq!(all[0].speed.value().unwrap().received, 1300.);
    }

    #[test]
    fn what_several_rows_share_counts_once() {
        let links = ["0.0.0.0", "192.0.2.1"]
            .map(|local| link(key(true, 7, end(local, 5353), None), Some("a")));
        let (here, there) = (end("192.0.2.1", 5353), end("192.0.2.9", 5353));
        let now = now(&[(true, 7, here, there, 100)]);
        for by in [By::Program, By::Address] {
            let all = with_speeds(&links, by, &now);
            let each = all.iter().map(|link| link.speed.value().unwrap().received);
            assert_eq!(each.collect::<Vec<_>>(), [100., 100.]);
            assert_eq!(total(all.iter().map(|l| &**l)).unwrap().received, 100.);
        }
    }

    #[test]
    fn what_each_address_has_for_itself_counts_for_each() {
        let row = |local| link(key(true, 7, end(local, 5353), None), Some("a"));
        let there = end("192.0.2.9", 5353);
        // The last was for everybody near.
        let now = now(&[
            (true, 7, end("192.0.2.1", 5353), there.clone(), 100),
            (true, 7, end("192.0.2.2", 5353), there.clone(), 20),
            (true, 7, end("0.0.0.0", 5353), there, 3),
        ]);
        let two = ["192.0.2.1", "192.0.2.2"].map(row);
        let three = ["192.0.2.1", "192.0.2.2", "0.0.0.0"].map(row);
        for (links, each) in [(&two[..], &[103., 23.][..]), (&three, &[103., 23., 123.])] {
            for by in [By::Program, By::Address] {
                let all = with_speeds(links, by, &now);
                let speeds = all.iter().map(|link| link.speed.value().unwrap().received);
                assert_eq!(speeds.collect::<Vec<_>>(), each);
                let all = total(all.iter().map(|l| &**l)).unwrap();
                assert_eq!(all.received, 123.);
            }
        }
    }

    #[test]
    fn without_an_administrator_there_are_no_speeds_but_all_else() {
        let there = end("198.51.100.7", 443);
        let links = [
            link(key(false, 7, end("192.0.2.1", 1), Some(there)), Some("b")),
            link(key(false, 7, end("0.0.0.0", 2), None), Some("B")),
            link(key(true, 7, end("0.0.0.0", 2), None), None),
        ];
        let lack = Shown::Unavailable(Lack::Administrator);
        let all = with_speeds(&links, By::Program, &lack);
        // Nothing of them is made anew.
        assert!(all.iter().zip(&links).all(|(a, b)| Arc::ptr_eq(a, b)));
        assert_eq!(total(all.iter().map(|l| &**l)), None);
        assert_eq!(Name::of(&all[0]), Name::of(&all[1]));
        assert_eq!(Name::of(&all[2]), Name::Number(7));
        // By address, what has none is not there.
        let all = with_speeds(&links, By::Address, &lack);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].speed, Shown::Unavailable(Lack::Administrator));
        let all = with_speeds(&links, By::Address, &Shown::Reading);
        assert_eq!(all[0].speed, Shown::Reading);
    }
}
