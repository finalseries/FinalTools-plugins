//! The connections put together by what has them or by who is at the other end, and how fast each and all of these are.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::Arc;

use super::speed::{Now, Speed};
use super::{Port, Rows};
use crate::hosts::Host;
use crate::links::{End, Key, Link};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Program,
    Address,
}

/// By which one is known from one time to the next.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Name {
    /// As all processes of one program are called.
    Program(String),
    /// It is not certain which process has this number.
    Number(u32),
    /// Of no process, as what is only still being closed.
    Nobody,
    Address(IpAddr, u32),
}

impl Name {
    fn of(host: &Host) -> Name {
        match host {
            Host::Of(_, name) => Name::Program(name.unspaced().to_lowercase()),
            Host::Unsure(pid, _) => Name::Number(*pid),
            Host::None | Host::NotRunning => Name::Nobody,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Row {
    pub link: Arc<Link>,
    /// Who is at the other end. Of UDP Windows' table never says it, so it is known only where something was heard.
    pub remote: Option<End>,
    /// None when nothing is heard at all.
    pub speed: Option<Speed>,
}

#[derive(Clone, Debug)]
pub struct Group {
    pub name: Name,
    pub rows: Vec<Row>,
    pub speed: Option<Speed>,
}

/// What a sum is of. Several rows may have one: then each shows it, but all together have it once.
#[derive(PartialEq, Eq, Hash)]
enum Share {
    Port(Port, Option<End>),
    Ends(Key),
}

/// The fastest first, and among those that are as fast by their names, so that they stay where they are.
pub fn groups(links: &[Arc<Link>], by: By, now: Option<&Now>) -> Vec<Group> {
    let rows = now.map(|now| (now, now.tally.by_row()));
    let mut all: HashMap<Name, (Group, HashSet<Share>)> = HashMap::new();
    for link in links {
        for row in rows_of(link, by, rows.as_ref()) {
            let name = match (by, &row.remote) {
                (By::Program, _) => Name::of(&link.host),
                (By::Address, Some(end)) => Name::Address(end.address, end.zone),
                (By::Address, None) => continue,
            };
            let share = match link.key.is_udp {
                true => Share::Port(
                    Port::of(link.key.owner, &link.key.local),
                    row.remote.clone(),
                ),
                false => Share::Ends(link.key.of_all()),
            };
            let (group, shares) = all.entry(name.clone()).or_insert_with(|| {
                let group = Group {
                    name,
                    rows: Vec::new(),
                    speed: rows.as_ref().map(|_| Speed::default()),
                };
                (group, HashSet::new())
            });
            if let Some((all, own)) = group.speed.as_mut().zip(row.speed) {
                if shares.insert(share) {
                    all.add(own);
                }
            }
            group.rows.push(row);
        }
    }
    let mut all: Vec<Group> = all.into_values().map(|(group, _)| group).collect();
    let fast = |speed: &Option<Speed>| speed.map_or(0., |speed| speed.both());
    for group in &mut all {
        group.rows.sort_by(|a, b| {
            let by_speed = fast(&b.speed).total_cmp(&fast(&a.speed));
            by_speed.then_with(|| (&a.link.key, &a.remote).cmp(&(&b.link.key, &b.remote)))
        });
    }
    all.sort_by(|a, b| {
        let by_speed = fast(&b.speed).total_cmp(&fast(&a.speed));
        by_speed.then_with(|| a.name.cmp(&b.name))
    });
    all
}

fn rows_of(link: &Arc<Link>, by: By, rows: Option<&(&Now, Rows)>) -> Vec<Row> {
    let row = |remote: Option<&End>, speed| Row {
        link: link.clone(),
        remote: remote.cloned(),
        speed,
    };
    match rows {
        Some((now, rows)) if by == By::Address && link.key.is_udp => {
            let port = Port::of(link.key.owner, &link.key.local);
            let others = rows.others(&port).iter();
            others
                .map(|(end, sums)| row(Some(end), Some(now.of(*sums))))
                .collect()
        }
        _ => {
            let speed = rows.map(|(now, rows)| now.of(rows.of(&link.key)));
            vec![row(link.remote(), speed)]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flows::{Flow, Sums, Tally};
    use crate::hosts::Doubt;
    use crate::links::tests::{end, key};
    use crate::metrics::identity::{Identity, Sequence};
    use crate::metrics::outside::{Outside, LONG};
    use std::time::Duration;

    fn link(key: Key, name: Option<&str>) -> Arc<Link> {
        let id = Identity {
            pid: key.owner,
            created: Some(1),
            sequence: Sequence::Known(1),
        };
        let host = match name {
            Some(name) => Host::Of(id, Arc::new(Outside::of(name, LONG))),
            None => Host::Unsure(key.owner, Doubt::Gone),
        };
        Arc::new(Link {
            key,
            state: None,
            host,
            times: 1,
        })
    }

    fn now(all: &[(bool, u32, End, End, u64)]) -> Now {
        let mut tally = Tally::default();
        for (is_udp, owner, local, remote, received) in all.iter().cloned() {
            let flow = Flow {
                is_udp,
                owner,
                local,
                remote,
            };
            tally.flows.insert(flow, Sums { received, sent: 0 });
        }
        Now {
            tally,
            over: Duration::from_secs(1),
            is_short: false,
        }
    }

    fn told(all: &[Group]) -> Vec<(Name, usize, f64)> {
        let each = all.iter();
        each.map(|g| (g.name.clone(), g.rows.len(), g.speed.unwrap().received))
            .collect()
    }

    fn program(name: &str) -> Name {
        Name::Program(name.into())
    }

    fn address(of: &str) -> Name {
        Name::Address(of.parse().unwrap(), 0)
    }

    #[test]
    fn the_processes_of_one_program_are_together_and_the_fastest_is_first() {
        let there = end("198.51.100.7", 443);
        let (a, b, c) = (
            end("192.0.2.1", 1),
            end("192.0.2.1", 2),
            end("192.0.2.1", 3),
        );
        let links = [
            link(key(false, 7, a.clone(), Some(there.clone())), Some("A.exe")),
            link(key(false, 8, b.clone(), Some(there.clone())), Some("a.exe")),
            link(key(false, 9, c.clone(), Some(there.clone())), Some("b.exe")),
            link(key(false, 10, end("0.0.0.0", 4), None), None),
        ];
        let now = now(&[
            (false, 7, a, there.clone(), 10),
            (false, 8, b, there.clone(), 20),
            (false, 9, c, there, 500),
        ]);
        let all = groups(&links, By::Program, Some(&now));
        let should = [
            (program("b.exe"), 1, 500.),
            (program("a.exe"), 2, 30.),
            (Name::Number(10), 1, 0.),
        ];
        assert_eq!(told(&all), should);
        assert_eq!(all[1].rows[0].link.key.owner, 8);
        let all = groups(&links, By::Address, Some(&now));
        assert_eq!(told(&all), [(address("198.51.100.7"), 3, 530.)]);
    }

    /// As of a browser, most of whose data comes by UDP from a few servers over one port.
    #[test]
    fn with_udp_it_is_known_who_is_at_the_other_end() {
        let here = end("192.0.2.1", 50_000);
        let (one, two) = (end("198.51.100.7", 443), end("198.51.100.8", 443));
        let links = [link(key(true, 7, end("0.0.0.0", 50_000), None), Some("a"))];
        let now = now(&[
            (true, 7, here.clone(), one, 1000),
            (true, 7, here.clone(), two, 300),
            // Its process has ended meanwhile.
            (true, 8, here, end("198.51.100.9", 443), 5),
        ]);
        let all = groups(&links, By::Address, Some(&now));
        let should = [
            (address("198.51.100.7"), 1, 1000.),
            (address("198.51.100.8"), 1, 300.),
        ];
        assert_eq!(told(&all), should);
        let all = groups(&links, By::Program, Some(&now));
        assert_eq!(told(&all), [(program("a"), 1, 1300.)]);
        assert_eq!(all[0].rows[0].remote, None);
    }

    #[test]
    fn what_several_rows_share_counts_once() {
        let links = ["0.0.0.0", "192.0.2.1"]
            .map(|local| link(key(true, 7, end(local, 5353), None), Some("a")));
        let now = now(&[(true, 7, end("192.0.2.1", 5353), end("192.0.2.9", 5353), 100)]);
        for by in [By::Program, By::Address] {
            let all = groups(&links, by, Some(&now));
            assert_eq!((all[0].rows.len(), all.len()), (2, 1));
            assert_eq!(all[0].speed.unwrap().received, 100.);
            let each = all[0].rows.iter().map(|row| row.speed.unwrap().received);
            assert_eq!(each.collect::<Vec<_>>(), [100., 100.]);
        }
    }

    #[test]
    fn without_an_administrator_there_are_no_speeds_but_still_groups() {
        let there = end("198.51.100.7", 443);
        let links = [
            link(key(false, 7, end("192.0.2.1", 1), Some(there)), Some("b")),
            link(key(true, 7, end("0.0.0.0", 2), None), Some("a")),
        ];
        let all = groups(&links, By::Program, None);
        let names: Vec<_> = all.iter().map(|g| g.name.clone()).collect();
        assert_eq!(names, [program("a"), program("b")]);
        assert!(all.iter().all(|g| g.speed.is_none()));
        assert!(all.iter().all(|g| g.rows[0].speed.is_none()));
        assert_eq!(groups(&links, By::Address, None).len(), 1);
    }
}
