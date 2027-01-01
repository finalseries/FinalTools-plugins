//! The automatic checks of 03 that need real processes, disks and time:
//!
//!   cargo test -p system-monitor --features trial --test metrics
//!   cargo test -p system-monitor --features trial --test metrics -- --ignored   those that load the computer
//!
//! Each runs in a process of its own, with a folder of its own for what it has go wrong (src/trial.rs).
#![cfg(windows)]

mod alone;
mod sample;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use alone::{alone, Wishes};
use sample::{again, Grandchild, Made, Sample, NO_WINDOW};
use system_monitor::metrics::details::About;
use system_monitor::metrics::hub::Hub;
use system_monitor::metrics::identity::{Checker, Sequence, Verdict};
use system_monitor::metrics::processes::{parent, List, Process};
use system_monitor::metrics::sys::plug;
use system_monitor::source::{Lack, Shown};
use windows::Win32::Foundation::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::*;

const SECOND: Duration = Duration::from_secs(1);

#[test]
#[ignore = "what the other processes of these tests run"]
fn sample() {
    sample::does();
}

struct Watch {
    hub: Hub,
    woken: Receiver<()>,
    /// When updates were last waited for.
    since: Instant,
}

impl Watch {
    fn new(interval: Duration) -> Watch {
        let (wake, woken) = channel();
        let wake = Mutex::new(wake);
        let hub = Hub::new(interval, move || {
            let _ = wake.lock().unwrap().send(());
        });
        let since = Instant::now();
        Watch { hub, woken, since }
    }

    /// For that long, with `each` after every change.
    fn watch(&mut self, long: Duration, mut each: impl FnMut(&Hub, Instant)) {
        let end = Instant::now() + long;
        self.until(long + SECOND, "", |hub, now| {
            each(hub, now);
            now >= end
        });
    }

    fn until(
        &mut self,
        limit: Duration,
        what: &str,
        mut is: impl FnMut(&Hub, Instant) -> bool,
    ) -> Duration {
        let began = Instant::now();
        loop {
            let now = Instant::now();
            self.hub.tick(now);
            if is(&self.hub, now) {
                return began.elapsed();
            }
            assert!(began.elapsed() < limit, "{what}: not within {limit:?}");
            let left = self.hub.due(now).saturating_duration_since(now);
            let _ = self
                .woken
                .recv_timeout(left.min(Duration::from_millis(100)));
        }
    }

    /// It was asked for everything so many times more.
    fn updates(&mut self, many: u64) {
        self.since = Instant::now();
        let to = self.hub.updates() + many;
        self.until(SECOND * 60, "updates", |hub, _| hub.updates() >= to);
    }

    /// One that was read since then: while an answer is late the one before it is still shown, for as long as it holds.
    fn list(&mut self) -> List {
        let mut list = None;
        let since = self.since;
        self.until(SECOND * 10, "a list", |hub, now| {
            let is_new = hub.processes.read_at() >= since;
            list = hub.processes.shown(now).value().filter(|_| is_new).cloned();
            list.is_some()
        });
        list.unwrap()
    }

    /// The process of that number as it is now, and not as it was.
    fn find(&mut self, pid: u32) -> Option<Process> {
        self.updates(2);
        let list = self.list();
        list.all.iter().find(|p| p.id.pid == pid).cloned()
    }
}

// --- 1. numbers that are given again ---

/// SM-REQ-301 to 304, for twenty numbers.
#[test]
fn a_number_given_again_is_of_another_process() {
    alone("a_number_given_again_is_of_another_process", "", |_| {
        let checker = Checker::default();
        let mut watch = Watch::new(SECOND);
        // Made the same way as the second ones, so that the name, the path and the command line are the same.
        let first: Vec<_> = (0..60).map(|_| Made::new()).collect();
        let numbers: Vec<_> = first.iter().map(Made::id).collect();
        watch.updates(2);
        let list = watch.list();
        let find = |list: &List, pid| list.all.iter().find(|p| p.id.pid == pid).cloned();
        let before: Vec<_> = numbers
            .iter()
            .map(|n| find(&list, *n).expect("the first"))
            .collect();
        for (made, before) in first.into_iter().zip(&before) {
            let Verdict::Same(held) = checker.check(&before.id) else {
                panic!("the first is there")
            };
            assert_eq!(held.read_back(), Some(before.id));
            drop(held);
            made.end();
            assert!(matches!(checker.check(&before.id), Verdict::Gone));
        }

        let began = Instant::now();
        let second = again(&numbers, 20, SECOND * 90);
        println!("{} given again in {:?}", second.len(), began.elapsed());
        assert!(second.len() >= 20);
        for before in &before {
            assert!(matches!(checker.check(&before.id), Verdict::Gone));
        }
        let numbers: Vec<_> = second.iter().map(Made::id).collect();
        // The next one may have been read while they were being made.
        watch.updates(2);
        let list = watch.list();
        let mut held = Vec::new();
        for before in before.iter().filter(|b| numbers.contains(&b.id.pid)) {
            let after = find(&list, before.id.pid).expect("the second");
            assert!(!after.id.is(&before.id));
            assert_ne!(after.id.created, before.id.created);
            // A Windows without them has none for either.
            if before.id.sequence != Sequence::Unsupported {
                assert_ne!(after.id.sequence, before.id.sequence);
            }
            assert_eq!(after.name, before.name);
            assert_eq!(
                (after.processor, after.moved),
                (Shown::Reading, Shown::Reading)
            );
            assert!(!list.all.iter().any(|p| p.id.is(&before.id)));
            let Verdict::Same(it) = checker.check(&after.id) else {
                panic!("the second is there")
            };
            assert_eq!(it.identity(), after.id);
            held.push(it);
        }

        // Those that are held keep their numbers from all others, for longer than it took before.
        second.into_iter().for_each(Made::end);
        let long = (began.elapsed() * 2).max(SECOND * 10);
        assert!(again(&numbers, 1, long).is_empty());
        assert!(held.iter().all(|h| h.read_back().is_none()));
    });
}

/// SM-REQ-303, 305 and the one with a sequence number that cannot be read.
#[test]
fn what_cannot_be_read_is_never_the_same() {
    alone("what_cannot_be_read_is_never_the_same", "", |wishes| {
        let checker = Checker::default();
        let sample = Sample::new("waits");
        let pid = sample.id();
        let mut watch = Watch::new(SECOND);
        let known = watch.find(pid).unwrap();
        assert!(matches!(checker.check(&known.id), Verdict::Same(_)));

        wishes.wish("checks-undated");
        assert!(matches!(checker.check(&known.id), Verdict::Unsure));
        wishes.unwish("checks-undated");
        wishes.wish("checks-hang");
        let began = Instant::now();
        assert!(matches!(checker.check(&known.id), Verdict::Unsure));
        assert!(
            began.elapsed() < Duration::from_millis(2300),
            "{:?}",
            began.elapsed()
        );
        wishes.unwish("checks-hang");

        // Without its beginning it is listed, and can be neither chosen nor acted on.
        wishes.wish_with("created-hidden", &pid.to_string());
        let undated = watch.find(pid).unwrap();
        assert!(!undated.id.is_known());
        let lack = Shown::Unavailable(Lack::Unknown);
        assert_eq!((undated.processor, undated.moved), (lack, lack));
        assert!(matches!(checker.check(&undated.id), Verdict::Unsure));
        assert!(!watch.list().all.iter().any(|p| p.id.is(&known.id)));
        wishes.unwish("created-hidden");
        assert!(watch.find(pid).unwrap().id.is(&known.id));

        if known.id.sequence == Sequence::Unsupported {
            println!("this Windows has no sequence numbers");
            return;
        }
        // Without its number it stays the same to look at, and nothing may be done to it.
        wishes.wish_with("sequence-hidden", &pid.to_string());
        let first = watch.find(pid).unwrap();
        assert_eq!(first.id.sequence, Sequence::Unread);
        assert!(!first.id.is(&known.id));
        for _ in 0..10 {
            watch.updates(1);
            let now = watch.list().all.iter().find(|p| p.id.pid == pid).cloned();
            assert!(now.unwrap().id.is(&first.id));
        }
        assert!(matches!(checker.check(&first.id), Verdict::Unsure));
        assert!(matches!(checker.check(&known.id), Verdict::Unsure));
        wishes.unwish("sequence-hidden");
        assert!(!watch.find(pid).unwrap().id.is(&first.id));
    });
}

/// SM-REQ-306.
#[test]
fn a_parent_is_not_whoever_has_its_number() {
    alone("a_parent_is_not_whoever_has_its_number", "", |_| {
        // Several, since some other program may get a number first.
        let first: Vec<_> = (0..5).map(|_| Sample::new_parent()).collect();
        let mut watch = Watch::new(SECOND);
        watch.updates(2);
        let list = watch.list();
        let find = |list: &List, pid| list.all.iter().find(|p| p.id.pid == pid).cloned();
        // Each is let go of: a number is not given again while somebody holds its process.
        let ends = |(sample, child): (Sample, Grandchild)| {
            let of = find(&list, child.id()).unwrap();
            assert_eq!(parent(&of, &list.all).map(|p| p.id.pid), Some(sample.id()));
            (sample.id(), child)
        };
        let first: Vec<_> = first.into_iter().map(ends).collect();
        watch.updates(2);
        let list = watch.list();
        for (_, child) in &first {
            assert!(parent(&find(&list, child.id()).unwrap(), &list.all).is_none());
        }
        let numbers: Vec<_> = first.iter().map(|(pid, _)| *pid).collect();
        let second = again(&numbers, 1, SECOND * 90);
        assert!(!second.is_empty());
        watch.updates(2);
        let list = watch.list();
        for (pid, child) in &first {
            let of = find(&list, child.id()).unwrap();
            assert_eq!(of.parent, *pid);
            assert!(parent(&of, &list.all).is_none());
            if second.iter().any(|s| s.id() == *pid) {
                assert!(find(&list, *pid).is_some());
            }
        }
    });
}

// --- 2. sources that fail ---

/// Every value that is of a moment, by its name.
fn values(hub: &Hub, now: Instant) -> BTreeMap<String, Shown<f64>> {
    let mut all = BTreeMap::new();
    let mut add = |name: String, value: Shown<f64>| {
        all.insert(name, value);
    };
    add(
        "processors".into(),
        hub.processors.shown(now).and_then(|p| p.all),
    );
    add(
        "memory".into(),
        hub.memory.shown(now).map(|m| m.used() as f64),
    );
    add(
        "battery".into(),
        hub.battery.shown(now).and_then(|b| match b {
            None => Shown::Value(0.),
            Some(b) => b.percent.map(f64::from),
        }),
    );
    match hub.network.shown(now) {
        Shown::Value(network) => {
            for (n, each) in network.each.iter().enumerate() {
                add(format!("network {n} received"), each.received);
                add(format!("network {n} sent"), each.sent);
            }
        }
        other => add("network".into(), other.map(|_| 0.)),
    }
    let own = std::process::id();
    let list = hub.processes.shown(now);
    let id = list.and_then(|l| match l.all.iter().find(|p| p.id.pid == own) {
        Some(p) => Shown::Value(p),
        None => Shown::Unavailable(Lack::NotProvided),
    });
    add("process time".into(), id.and_then(|p| p.processor));
    add("process moved".into(), id.and_then(|p| p.moved));
    add("process private".into(), id.map(|p| p.private as f64));
    add(
        "process traffic".into(),
        id.and_then(|p| hub.traffic_of(&p.id, now)),
    );
    add(
        "title".into(),
        id.and_then(|p| p.title.as_ref()).map(|_| 0.),
    );
    let used = id
        .and_then(|p| hub.cards_of(&p.id, now))
        .and_then(|u| u.most);
    if hub.cards(now).value().is_none_or(|c| !c.is_empty()) {
        add("card of process".into(), used.map(|(share, _)| share));
    }
    match hub.disks(now) {
        Shown::Value(disks) => {
            for (n, disk) in disks.iter().enumerate() {
                add(format!("disk {n} read"), disk.shown.and_then(|d| d.read));
                add(
                    format!("disk {n} written"),
                    disk.shown.and_then(|d| d.written),
                );
                add(
                    format!("disk {n} active"),
                    disk.shown.and_then(|d| d.active),
                );
            }
        }
        other => add("disk".into(), other.map(|_| 0.)),
    }
    match hub.volumes(now) {
        Shown::Value(volumes) => {
            for volume in volumes {
                let free = volume.shown.and_then(|v| v.free).map(|f| f as f64);
                add(format!("volume {}", volume.of.letter), free);
            }
        }
        other => add("volume".into(), other.map(|_| 0.)),
    }
    match hub.cards(now) {
        Shown::Value(cards) => {
            for (n, card) in cards.iter().enumerate() {
                add(format!("card {n} usage"), card.shown.and_then(|c| c.usage));
                add(
                    format!("card {n} memory"),
                    card.shown.map(|c| c.dedicated as f64),
                );
            }
        }
        other => add("card".into(), other.map(|_| 0.)),
    }
    all
}

/// Why there is nothing of this source on this computer, if its list was read and that is all.
fn is_without(source: &str, hub: &Hub, now: Instant) -> Option<&'static str> {
    match source {
        "network" => {
            let networks = hub.network.shown(now).value()?;
            networks.each.is_empty().then_some("no network interface")
        }
        "cards" => {
            let cards = hub.cards(now).value()?;
            let asleep = Shown::Unavailable(Lack::Asleep);
            // The one that Windows has when there is no driver, as in a virtual machine, counts nothing.
            let is_basic = |name: &str| {
                ["基本显示", "Basic Display"]
                    .iter()
                    .any(|b| name.contains(b))
            };
            let mut all = cards.iter();
            all.all(|c| c.shown.map(|_| ()) == asleep || is_basic(&c.of.name.shown()))
                .then_some("no card that is awake and counts")
        }
        _ => None,
    }
}

/// The names of the values that hang on a source.
fn hangs_on(source: &str) -> &'static [&'static str] {
    match source {
        "processors" => &["processors"],
        "memory" => &["memory"],
        "battery" => &["battery"],
        "network" => &["network"],
        "processes" => &["process ", "title", "card of process"],
        "titles" => &["title"],
        "traffic" => &["process traffic"],
        "devices" => &["disk", "volume", "card"],
        "disks" => &["disk"],
        "volumes" => &["volume"],
        "cards" => &["card"],
        other => panic!("{other}?"),
    }
}

const SOURCES: [&str; 11] = [
    "processors",
    "memory",
    "battery",
    "network",
    "processes",
    "titles",
    "traffic",
    "devices",
    "disks",
    "volumes",
    "cards",
];

/// SM-REQ-322 to 328, SM-EDGE-304 and 305, for each source beside each other. With `LONG=60` it is silent for as long as
/// the acceptance has it.
#[test]
fn what_fails_is_missing_and_the_rest_goes_on() {
    let name = "what_fails_is_missing_and_the_rest_goes_on";
    if let Ok(source) = std::env::var("WITH") {
        return alone(name, &source, |wishes| fails(&source, wishes));
    }
    std::thread::scope(|scope| {
        let all: Vec<_> = SOURCES
            .iter()
            .map(|s| scope.spawn(|| alone(name, s, |_| {})))
            .collect();
        let failed = all.into_iter().filter_map(|t| t.join().err()).count();
        assert_eq!(failed, 0, "sources");
    });
}

fn fails(source: &str, wishes: &Wishes) {
    let long = std::env::var("LONG")
        .ok()
        .and_then(|l| l.parse().ok())
        .unwrap_or(9);
    // Where there is no window at all, as on a desktop made for this test, Windows says that it could not list them.
    let _window = Sample::new("windows=one");
    let mut watch = Watch::new(SECOND);
    let depends = |name: &str| hangs_on(source).iter().any(|s| name.starts_with(s));
    // A card that sleeps, or a processor that was not there, is missing without this.
    let there = |hub: &Hub, now| -> HashSet<String> {
        let all = values(hub, now).into_iter();
        all.filter(|(_, v)| matches!(v, Shown::Value(_)))
            .map(|(n, _)| n)
            .collect()
    };
    watch.updates(4);
    watch.updates(1);
    let was = values(&watch.hub, Instant::now());
    let usual = there(&watch.hub, Instant::now());
    if !usual.iter().any(|n| depends(n)) {
        let why = is_without(source, &watch.hub, Instant::now());
        println!("{source}: not checked, {}", why.expect("something of it"));
        return;
    }
    assert!(usual.iter().any(|n| !depends(n)));
    // Both change by themselves: a card falls asleep, a disk is waited for.
    // Titles have only half a second, which other work on this computer can take.
    let is_steady = |name: &str| !name.starts_with("card") && name != "title" && !depends(name);

    let lack_of = |how: &str| match how {
        "hangs" => Lack::NoAnswer,
        "refused" => match system_monitor::system::is_elevated() {
            true => Lack::Denied,
            false => Lack::Administrator,
        },
        "fails" => Lack::Unknown,
        _ => Lack::Unreasonable,
    };
    for how in ["refused", "fails", "odd", "hangs"] {
        wishes.wish("reads");
        wishes.wish(&format!("{source}-{how}"));
        let began = Instant::now();
        let lack = lack_of(how);
        // Titles have half a second, and then the next list has to come.
        let limit = match how {
            "hangs" => SECOND * 5 + Duration::from_millis(1300),
            _ => Duration::from_millis(2500),
        };
        let mut missing_after = None;
        let mut last = BTreeMap::new();
        watch.watch(
            if how == "hangs" {
                SECOND * long
            } else {
                SECOND * 4
            },
            |hub, now| {
                let all = values(hub, now);
                let mut is_missing = true;
                // Of a process only what is counted can be less than it was.
                let is_hit = |name: &str| {
                    let is_counted = name == "process time" || name == "process moved";
                    depends(name) && (source != "processes" || how != "odd" || is_counted)
                };
                for (name, value) in all.iter().filter(|(n, _)| is_hit(n)) {
                    match value {
                        Shown::Unavailable(why) if *why == lack => {}
                        // The one of the same kind but not of this source: a sleeping card.
                        Shown::Unavailable(Lack::Asleep) if name.starts_with("card") => {}
                        // One card sleeps and the other does this: there is no one reason.
                        Shown::Unavailable(Lack::Unknown) if name == "card of process" => {}
                        Shown::Unavailable(why) if began.elapsed() > limit => {
                            panic!("{source} {how}: {name} says {why:?}")
                        }
                        other => {
                            is_missing = false;
                            // SM-REQ-324: nothing takes its place, once it was missing.
                            assert!(
                                missing_after.is_none(),
                                "{source} {how}: {name} is {other:?}"
                            );
                        }
                    }
                }
                if is_missing && missing_after.is_none() {
                    missing_after = Some(began.elapsed());
                }
                for (name, value) in &all {
                    let is_new = !usual.contains(name);
                    let is_there = matches!(value, Shown::Value(_));
                    assert!(
                        is_there || is_new || !is_steady(name),
                        "{source} {how}: {name} is {value:?}"
                    );
                }
                last = all;
            },
        );
        let after = missing_after.unwrap_or_else(|| panic!("{source} {how}: {last:?}"));
        assert!(
            after < limit,
            "{source} {how}: missing only after {after:?}"
        );
        wishes.unwish(&format!("{source}-{how}"));
        // Two intervals and two seconds (SM-REQ-328), and no peak out of what was not seen.
        let back = watch.until(SECOND * 4, &format!("{source} after {how}"), |hub, now| {
            let all = values(hub, now);
            for (name, value) in all.iter().filter(|(n, _)| depends(n)) {
                if let Shown::Value(share) = value {
                    let is_share = ["processors", "process time", "active", "usage"];
                    let is_share = is_share.iter().any(|s| name.contains(s));
                    assert!(!is_share || (0. ..=1.).contains(share), "{name}: {share}");
                    let is_rate = ["read", "written", "received", "sent", "moved"];
                    let is_rate = is_rate.iter().any(|s| name.ends_with(s));
                    assert!(
                        *share >= 0. && (!is_rate || *share < 1e13),
                        "{name}: {share}"
                    );
                }
            }
            for volume in hub.volumes(now).value().iter().flatten() {
                if let Some(space) = volume.shown.value() {
                    let (free, size) = (space.free.value(), space.size.value());
                    assert!(free <= size, "{}: {free:?} of {size:?}", volume.of.letter);
                }
            }
            // The cards may have fallen asleep meanwhile. Nothing else may be the matter with one that was not before.
            let cards = all
                .iter()
                .filter(|(n, _)| n.starts_with("card") && *n != "card of process");
            let is_as_before = |n: &String, v| was.get(n) == Some(v);
            let is_back =
                |v: &Shown<f64>| matches!(v, Shown::Value(_) | Shown::Unavailable(Lack::Asleep));
            let is_any = cards.clone().any(|(_, v)| matches!(v, Shown::Value(_)));
            let used = all.get("card of process");
            let has_cards = !hangs_on(source).iter().any(|s| s.contains("card"))
                || cards.clone().all(|(n, v)| is_back(v) || is_as_before(n, v))
                    && (!is_any || matches!(used, Some(Shown::Value(_))));
            let must = usual
                .iter()
                .filter(|n| depends(n) && !n.starts_with("card"));
            has_cards
                && must
                    .into_iter()
                    .all(|n| matches!(all.get(n), Some(Shown::Value(_))))
        });
        println!("{source} {how}: missing after {after:?}, back after {back:?}");
    }
    never_two_at_once(source, wishes);
    begins_again(source, wishes, &mut watch);
}

/// Each reading ends before the next of the same source begins (SM-REQ-327).
fn never_two_at_once(source: &str, wishes: &Wishes) {
    let (mut open, mut count) = (HashSet::new(), 0);
    for line in wishes.said("reads.txt") {
        let parts: Vec<&str> = line.split(' ').collect();
        let of = (parts[1].to_owned(), parts[3].to_owned());
        match parts[2] {
            "begins" => assert!(open.insert(of), "{source}: {line}"),
            _ => assert!(open.remove(&of), "{source}: {line}"),
        }
        count += 1;
    }
    assert!(count > 20);
}

/// The numbers of a source that count begin at 0 again, and later stand still.
fn begins_again(source: &str, wishes: &Wishes, watch: &mut Watch) {
    let depends = |name: &str| hangs_on(source).iter().any(|s| name.starts_with(s));
    let counts = |name: &str| {
        depends(name)
            && !["private", "memory", "card of", "title"]
                .iter()
                .any(|s| name.contains(s))
    };
    if !["processors", "network", "processes", "disks"].contains(&source) {
        return;
    }
    let odd = Shown::Unavailable(Lack::Unreasonable);
    wishes.wish(&format!("{source}-zero"));
    let mut were_odd = HashSet::new();
    watch.watch(SECOND * 4, |hub, now| {
        for (name, value) in values(hub, now).into_iter().filter(|(n, _)| counts(n)) {
            match value {
                Shown::Unavailable(_) => {
                    assert_eq!(value, odd, "{name}");
                    were_odd.insert(name);
                }
                Shown::Value(v) => assert!((0. ..1e13).contains(&v), "{name}: {v}"),
                Shown::Reading => {}
            }
        }
    });
    // One whose number was 0 all along has not begun again.
    assert!(!were_odd.is_empty(), "{source}");
    if source != "processes" {
        let all = values(&watch.hub, Instant::now());
        let back = all.iter().filter(|(n, _)| counts(n));
        assert!(
            back.clone().all(|(_, v)| matches!(v, Shown::Value(_))),
            "{all:?}"
        );
    }
    wishes.wish(&format!("{source}-stops"));
    watch.updates(3);
    // At the end of the update that was just asked for.
    std::thread::sleep(Duration::from_millis(300));
    watch.watch(Duration::from_millis(300), |_, _| {});
    for (name, value) in values(&watch.hub, Instant::now())
        .into_iter()
        .filter(|(n, _)| counts(n))
    {
        match source {
            "processors" => assert_eq!(value, odd, "processors that stand still are not idle"),
            _ if name.ends_with("active") => assert!(value.value().is_some()),
            _ => assert_eq!(value, Shown::Value(0.), "{name}: nothing done is a real 0"),
        }
    }
}

/// The same for what is asked once for each process, so that it has to fail from the start.
#[test]
fn details_that_fail_are_missing_and_come_back() {
    let name = "details_that_fail_are_missing_and_come_back";
    const CASES: [&str; 8] = [
        "details-hangs",
        "details-refused",
        "details-fails",
        "details-odd",
        "files-hangs",
        "files-refused",
        "files-fails",
        "files-odd",
    ];
    if let Ok(wish) = std::env::var("WITH") {
        return alone(name, &wish, |wishes| details_fail(&wish, wishes));
    }
    std::thread::scope(|scope| {
        let all: Vec<_> = CASES
            .iter()
            .map(|c| scope.spawn(|| alone(name, c, |_| {})))
            .collect();
        let failed = all.into_iter().filter_map(|t| t.join().err()).count();
        assert_eq!(failed, 0, "cases");
    });
}

fn details_fail(wish: &str, wishes: &Wishes) {
    let (source, how) = wish.split_once('-').unwrap();
    let lack = match how {
        "hangs" => Lack::NoAnswer,
        "refused" if system_monitor::system::is_elevated() => Lack::Denied,
        "refused" => Lack::Administrator,
        "fails" => Lack::Unknown,
        _ => Lack::Unreasonable,
    };
    wishes.wish(wish);
    let mut watch = Watch::new(SECOND);
    let own = watch.find(std::process::id()).unwrap().id;
    let state = |hub: &Hub, now| -> (Shown<()>, Shown<()>) {
        let file = hub.file(&own, now).and_then(|about| match &**about {
            About::Said(_) => Shown::Value(()),
            About::Unavailable(lack) => Shown::Unavailable(*lack),
            About::Left(why) => panic!("{why:?}"),
        });
        (
            hub.details(&own, now)
                .and_then(|d| d.path.as_ref())
                .map(|_| ()),
            file,
        )
    };
    let is = |hub: &Hub, now| match (source, state(hub, now)) {
        ("details", (details, file)) => details == Shown::Unavailable(lack) && file == details,
        (_, (details, file)) => details == Shown::Value(()) && file == Shown::Unavailable(lack),
    };
    // How soon is only laid down for one that does not answer. The others wait for their turn, which comes late on a computer
    // where other tests make processes all the time.
    let limit = SECOND * if how == "hangs" { 7 } else { 20 };
    let after = watch.until(limit, wish, is);
    watch.watch(SECOND * 2, |hub, now| {
        assert!(is(hub, now), "{wish}: {:?}", state(hub, now));
        assert!(hub.processors.shown(now).value().is_some());
    });
    wishes.unwish(wish);
    let limit = if how == "hangs" {
        SECOND * 8
    } else {
        SECOND * 4
    };
    let back = watch.until(limit, wish, |hub, now| {
        let (details, file) = state(hub, now);
        let of = if source == "files" { file } else { details };
        of == Shown::Value(())
    });
    println!("{wish}: missing after {after:?}, back after {back:?}");
}

// --- 3. what disks are asked ---

/// One line of asks.txt: the thread that asked, the code and what comes after it, and the device.
fn asks(wishes: &Wishes) -> Vec<(String, String, String)> {
    let of = |line: String| {
        let (thread, rest) = line.split_once(' ').unwrap();
        let (what, path) = rest.rsplit_once(' ').unwrap();
        (thread.to_owned(), what.to_owned(), path.to_owned())
    };
    wishes.said("asks.txt").into_iter().map(of).collect()
}

const ONCE: [&str; 5] = [
    "002d1080",
    "002d1400 0",
    "002d1400 7",
    "000700a0",
    "00560000",
];
const OFTEN: [&str; 2] = ["00070020", "00000000"];
/// While others use the disk (C14).
const TEMPERATURE: &str = "002d1400 52";

/// Since its last question the thread has asked for the power of the disk, or of those the volume may be on.
fn power_comes_first(asked: &[(String, String, String)]) {
    let disks = plug::disks().unwrap();
    let volumes = plug::volumes().unwrap();
    let may_be_on = |path: &str| -> BTreeSet<String> {
        let volume = volumes.iter().find(|v| path.ends_with(&v.device));
        let volume = volume.unwrap_or_else(|| panic!("{path} is no volume"));
        let on = plug::candidates(volume, &disks).into_iter();
        on.map(|d| d.plugged.path.clone()).collect()
    };
    let mut on: HashMap<&str, BTreeSet<String>> = HashMap::new();
    for (thread, what, path) in asked {
        let on = on.entry(thread).or_default();
        let is_right = match what.as_str() {
            "power" => {
                on.insert(path.clone());
                continue;
            }
            // Not known yet, so it is all of them.
            "00560000" => may_be_on(path).is_subset(on),
            "00000000" => !on.is_empty() && on.is_subset(&may_be_on(path)),
            _ => on.contains(path),
        };
        assert!(is_right, "{what} {path}, after the power of {on:?}");
        on.clear();
    }
}

/// SM-REQ-329 and 330 as far as this program asks itself. What Windows sends for it is seen by DTrace alone.
#[test]
fn disks_are_asked_what_is_allowed_when_it_is() {
    alone("disks_are_asked_what_is_allowed_when_it_is", "", |wishes| {
        wishes.wish("reads");
        let mut watch = Watch::new(SECOND);
        watch.watch(SECOND * 6, |_, _| {});
        let first = asks(wishes);
        let mut count: HashMap<(String, String), u32> = HashMap::new();
        for (_, what, path) in &first {
            let is_known = ONCE.contains(&what.as_str())
                || OFTEN.contains(&what.as_str())
                || [TEMPERATURE, "power"].contains(&what.as_str());
            assert!(is_known, "{what} {path}");
            *count.entry((what.clone(), path.clone())).or_default() += 1;
        }
        power_comes_first(&first);
        let updates = watch.hub.updates();
        for ((what, path), count) in &count {
            if ONCE.contains(&what.as_str()) {
                assert_eq!(*count, 1, "{what} {path}");
            } else if OFTEN.contains(&what.as_str()) {
                // The first is asked when the disk is found, before the next update.
                assert!(
                    u64::from(*count) <= updates,
                    "{what} {path}: {count} in {updates} updates"
                );
            } else if what == TEMPERATURE {
                assert_eq!(*count, 1, "{path}: more than once in ten seconds");
            }
        }
        for what in ONCE.iter().chain(&OFTEN) {
            assert!(count.keys().any(|(w, _)| w == what), "{what} was not asked");
        }

        // Nothing but its power while it sleeps or nobody knows.
        for wish in ["power-asleep", "power-unknown"] {
            let lack = match wish {
                "power-asleep" => Lack::Asleep,
                _ => Lack::SleepUnknown,
            };
            wishes.wish(wish);
            watch.updates(2);
            std::thread::sleep(Duration::from_millis(500));
            wishes.unwish("reads");
            std::fs::remove_file(wishes.0.join("asks.txt")).unwrap();
            wishes.wish("reads");
            watch.watch(SECOND * 4, |hub, now| {
                for disk in hub.disks(now).value().unwrap() {
                    let disk = disk.shown.value().unwrap();
                    assert_eq!(disk.read, Shown::Unavailable(lack));
                    assert_eq!(disk.active, Shown::Unavailable(lack));
                    // What was known of it stays.
                    assert!(disk.name.as_ref().value().is_some() && disk.size.value().is_some());
                }
                for volume in hub.volumes(now).value().unwrap() {
                    let space = volume.shown.value().unwrap();
                    assert_eq!(space.free, Shown::Unavailable(lack));
                    assert!(space.size.value().is_some());
                }
            });
            let asked = asks(wishes);
            assert!(asked.len() > 4);
            assert!(
                asked.iter().all(|(_, what, _)| what == "power"),
                "{asked:?}"
            );
            wishes.unwish(wish);
            watch.until(SECOND * 4, "awake again", |hub, now| {
                let disks = hub.disks(now).value().unwrap();
                disks
                    .iter()
                    .all(|d| d.shown.and_then(|d| d.read).value().is_some())
            });
        }
        // They were known, so waking up is no reason to ask for them again.
        let again: Vec<_> = asks(wishes)
            .into_iter()
            .filter(|(_, w, _)| ONCE.contains(&w.as_str()))
            .collect();
        assert!(again.is_empty(), "{again:?}");
    });
}

/// SM-REQ-330: asleep from the start, and a first question that fails.
#[test]
fn a_disk_that_wakes_is_asked_once() {
    alone("a_disk_that_wakes_is_asked_once", "", |wishes| {
        let once = |wishes: &Wishes| {
            let all = asks(wishes).into_iter();
            all.filter(|(_, w, _)| ONCE.contains(&w.as_str())).count()
        };
        let names = |hub: &Hub, now| -> Vec<Shown<()>> {
            let disks = hub.disks(now).value().unwrap_or_default();
            disks
                .iter()
                .map(|d| d.shown.and_then(|d| d.name.as_ref()).map(|_| ()))
                .collect()
        };
        wishes.wish("reads");
        wishes.wish("power-asleep");
        let mut watch = Watch::new(SECOND);
        watch.updates(3);
        let asleep = names(&watch.hub, Instant::now());
        assert!(!asleep.is_empty());
        assert!(
            asleep
                .iter()
                .all(|n| *n == Shown::Unavailable(Lack::Asleep)),
            "{asleep:?}"
        );
        assert_eq!(once(wishes), 0);

        wishes.wish("asks-fail");
        wishes.unwish("power-asleep");
        watch.updates(4);
        let failed = once(wishes);
        assert!(failed > 0);
        let all = names(&watch.hub, Instant::now());
        assert!(
            all.iter().all(|n| *n == Shown::Unavailable(Lack::Unknown)),
            "{all:?}"
        );
        // Not again, although it would work now.
        wishes.unwish("asks-fail");
        watch.updates(4);
        assert_eq!(once(wishes), failed);

        wishes.wish("power-asleep");
        watch.updates(3);
        wishes.unwish("power-asleep");
        let is_known = |hub: &Hub, now| names(hub, now).iter().all(|n| *n == Shown::Value(()));
        watch.until(SECOND * 4, "asked again", is_known);
        watch.updates(3);
        assert_eq!(once(wishes) - failed, failed, "each once more");
    });
}

// --- 5. what other processes are asked, and titles ---

/// SM-REQ-309, 341.
#[test]
fn titles_are_of_visible_windows_and_a_hung_one_holds_nothing_up() {
    alone(
        "titles_are_of_visible_windows_and_a_hung_one_holds_nothing_up",
        "",
        |_| {
            let none = Sample::new("waits");
            let hidden = Sample::new("windows=hidden");
            let two = Sample::new("windows=one|two");
            let hung = Sample::new("windows=hung");
            let marked = Sample::new("windows=a\u{202e}gpj.exe ");
            let mut watch = Watch::new(SECOND);
            watch.updates(3);
            let list = watch.list();
            let title = |sample: &Sample| {
                let of = list.all.iter().find(|p| p.id.pid == sample.id()).unwrap();
                of.title
                    .as_ref()
                    .value()
                    .unwrap_or_else(|| panic!("{:?}", of.title))
                    .shown()
            };
            assert_eq!(
                (title(&none), title(&hidden)),
                (String::new(), String::new())
            );
            assert!(["one", "two"].contains(&title(&two).as_str()));
            assert_eq!(title(&hung), "hung");
            assert_eq!(title(&marked), "a[U+202E]gpj.exe[U+0020]");
            assert!(watch.hub.processors.shown(Instant::now()).value().is_some());
        },
    );
}

/// SM-REQ-335, SM-SAFE-02 and SM-EDGE-312, 313.
#[test]
fn what_others_say_of_themselves_is_kept_as_it_is() {
    let name = "what_others_say_of_themselves_is_kept_as_it_is";
    alone(name, "", |_| {
        let folder = std::env::temp_dir().join(format!("sm-others-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (exe, other) = (folder.join("before.exe"), folder.join("after.exe"));
        std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        let mut sample = Sample::of(&exe, "changes");
        // The longest there can be, with everything in it that might be taken for something else.
        let root = std::env::var("SystemRoot").unwrap();
        let mut line =
            format!("{root}\\System32\\where.exe <b>x</b> https://example.com/\r\n\u{202e}%s ");
        line.extend(std::iter::repeat_n(
            'a',
            32_766 - line.encode_utf16().count(),
        ));
        let long = Made::of(&line);
        let mut watch = Watch::new(SECOND);
        watch.updates(3);
        let list = watch.list();
        let find = |pid| list.all.iter().find(|p| p.id.pid == pid).unwrap().id;
        let (of, long_of) = (find(sample.id()), find(long.id()));
        let command = |watch: &mut Watch, id| {
            let mut said = None;
            watch.until(SECOND * 9, "the command line", |hub, now| {
                let details = hub.details(&id, now).value();
                said = details.and_then(|d| d.command.as_ref().value().cloned());
                said.is_some()
            });
            said.unwrap()
        };
        let kept = command(&mut watch, long_of);
        assert!(!kept.is_cut());
        assert_eq!(kept.kept(), line.encode_utf16().collect::<Vec<_>>());
        assert!(kept
            .shown()
            .contains("<b>x</b> https://example.com/[U+000D][U+000A][U+202E]%s"));

        let before = command(&mut watch, of);
        sample.tell("go");
        sample.hears("ready");
        std::fs::rename(&exe, &other).unwrap();
        std::fs::write(&exe, "no program at all").unwrap();
        watch.hub.read_again(&of, Instant::now());
        watch.until(SECOND * 9, "the changed one", |hub, now| {
            let details = hub.details(&of, now).value();
            let now = details.and_then(|d| d.command.as_ref().value());
            now.is_some_and(|c| c.shown().starts_with("CHANGED") && *c != before)
        });
        let after = watch.find(sample.id()).unwrap();
        assert!(after.id.is(&of));
        assert!(after.processor.value().is_some());
        assert!(matches!(Checker::default().check(&of), Verdict::Same(_)));
        sample.end();
        std::fs::remove_dir_all(&folder).unwrap();
    });
}

/// SM-REQ-307 and 308: the same as Windows says to somebody else at the same time.
#[test]
fn all_processes_are_there_and_critical_ones_are_known() {
    alone(
        "all_processes_are_there_and_critical_ones_are_known",
        "",
        |_| {
            // Its name is one of Windows' own, which says nothing.
            let folder = std::env::temp_dir().join(format!("sm-critical-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            let named = folder.join("csrss.exe");
            std::fs::copy(std::env::current_exe().unwrap(), &named).unwrap();
            let mut sample = Sample::of(&named, "waits");
            let mut watch = Watch::new(SECOND);
            let of = watch.find(sample.id()).unwrap();
            assert_eq!(of.name.shown(), "csrss.exe");
            watch.until(SECOND * 9, "details", |hub, now| {
                hub.details(&of.id, now).value().is_some()
            });
            let critical = watch
                .hub
                .details(&of.id, Instant::now())
                .value()
                .unwrap()
                .critical;
            assert_eq!(critical, Shown::Value(false));

            let ids = |list: &List| list.all.iter().map(|p| p.id.pid).collect::<HashSet<u32>>();
            let before = ids(&watch.list());
            let theirs = tasklist();
            watch.updates(2);
            let after = watch.list();
            let ours = ids(&after);
            // Those that were there all the while.
            let lost: Vec<_> = before
                .intersection(&ours)
                .filter(|p| !theirs.contains(p))
                .collect();
            assert!(lost.is_empty(), "not in tasklist: {lost:?}");
            // Others begin and end all the time: only one that was there before and after was missed.
            let still = tasklist();
            let there = theirs.intersection(&still);
            let missed: Vec<_> = there.filter(|p| !ours.contains(p)).collect();
            assert!(missed.is_empty(), "only in tasklist: {missed:?}");

            let mut compared = (0, 0, 0);
            watch.until(SECOND * 9, "all details", |hub, now| {
                after
                    .all
                    .iter()
                    .all(|p| hub.details(&p.id, now) != Shown::Reading)
            });
            let now = Instant::now();
            for process in after.all.iter() {
                let ours = watch.hub.details(&process.id, now).and_then(|d| d.critical);
                match is_critical(process.id.pid) {
                    Err(()) => {}
                    Ok(Some(theirs)) => {
                        // It may have ended since.
                        if let Shown::Value(ours) = ours {
                            assert_eq!(ours, theirs, "{}", process.id.pid);
                            compared.0 += 1;
                            compared.1 += u32::from(theirs);
                        }
                    }
                    Ok(None) => {
                        assert!(
                            matches!(ours, Shown::Unavailable(_)),
                            "{}: {ours:?}",
                            process.id.pid
                        );
                        compared.2 += 1;
                    }
                }
            }
            println!(
                "{} compared, {} critical, {} refused",
                compared.0, compared.1, compared.2
            );
            assert!(compared.0 > 20);
            sample.end();
            let _ = std::fs::remove_dir_all(&folder);
        },
    );
}

/// The numbers of all processes, as Windows' own program has them.
fn tasklist() -> HashSet<u32> {
    let out = Command::new("tasklist")
        .args(["/fo", "csv", "/nh"])
        .creation_flags(NO_WINDOW)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let ids = text
        .lines()
        .filter_map(|l| l.split("\",\"").nth(1)?.parse::<u32>().ok());
    // Idle time is none.
    ids.filter(|pid| *pid != 0).collect()
}

/// How long it takes to know of every process what there is to know, from the start.
#[test]
fn all_details_are_there_soon() {
    alone("all_details_are_there_soon", "", |wishes| {
        wishes.wish("reads");
        let mut watch = Watch::new(SECOND);
        let list = watch.list();
        let there = |hub: &Hub, now, file: bool| {
            let all = list.all.iter().map(|p| p.id);
            all.filter(|id| match file {
                true => hub.file(id, now) == Shown::Reading,
                false => hub.details(id, now) == Shown::Reading,
            })
            .count()
        };
        let details = watch.until(SECOND * 9, "details", |hub, now| {
            there(hub, now, false) == 0
        });
        let mut late = 0;
        let files = watch.until(SECOND * 30, "files", |hub, now| {
            let is_late = |id| hub.file(id, now) == Shown::Unavailable(Lack::NoAnswer);
            late = late.max(list.all.iter().filter(|p| is_late(&p.id)).count());
            there(hub, now, true) == 0
        });
        let now = Instant::now();
        let mut lacks: HashMap<String, u32> = HashMap::new();
        let mut parts = [0; 5];
        for process in list.all.iter() {
            let Shown::Value(of) = watch.hub.details(&process.id, now) else {
                continue;
            };
            let has = [
                of.path.as_ref().value().is_some(),
                of.command.as_ref().value().is_some(),
                of.account.as_ref().value().is_some(),
                of.integrity.value().is_some(),
                of.critical.value().is_some(),
            ];
            parts
                .iter_mut()
                .zip(has)
                .for_each(|(n, has)| *n += u32::from(has));
            if let Shown::Unavailable(lack) = of.path {
                *lacks.entry(format!("{lack:?}")).or_default() += 1;
            }
        }
        println!(
            "{} processes; path, command, account, integrity, critical of {parts:?}; no path: {lacks:?}",
            list.all.len()
        );
        println!("details after {details:?}, files after {files:?}, {late} of them late");
        assert_eq!(late, 0);
    });
}

/// None if it may not be asked. An error if there is none of that number any more.
fn is_critical(pid: u32) -> Result<Option<bool>, ()> {
    // SAFETY: a place that outlives the call; the handle is closed once.
    unsafe {
        let process = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(process) => process,
            Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => return Ok(None),
            Err(_) => return Err(()),
        };
        let mut critical = windows::core::BOOL(0);
        let said = IsProcessCritical(process, &mut critical);
        let _ = CloseHandle(process);
        said.map(|()| Some(critical.as_bool())).map_err(|_| ())
    }
}

// --- what the values are worth ---

/// SM-REQ-314.
#[test]
fn memory_is_what_windows_says_of_the_process() {
    alone("memory_is_what_windows_says_of_the_process", "", |_| {
        let mut sample = Sample::new("memory");
        let mut watch = Watch::new(SECOND);
        let before = (
            watch.find(sample.id()).unwrap().private,
            private(sample.id()),
        );
        sample.tell("go");
        sample.hears("ready");
        let after = (
            watch.find(sample.id()).unwrap().private,
            private(sample.id()),
        );
        let (ours, theirs) = ((after.0 - before.0) as f64, (after.1 - before.1) as f64);
        println!("{ours} against {theirs}");
        assert!(theirs > 475. * f64::from(1 << 20));
        assert!((ours - theirs).abs() / theirs < 0.05);
    });
}

fn private(pid: u32) -> u64 {
    let mut of = PROCESS_MEMORY_COUNTERS_EX2::default();
    let size = size_of_val(&of) as u32;
    // SAFETY: the structure is of the length said and outlives the call; the handle is closed once.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).unwrap();
        GetProcessMemoryInfo(process, (&raw mut of).cast(), size).unwrap();
        let _ = CloseHandle(process);
    }
    of.PrivateWorkingSetSize as u64
}

/// SM-REQ-316, for files: 256 MB written and read again. The rates times the time between the readings are the bytes.
#[test]
fn bytes_moved_are_those_of_the_files() {
    alone("bytes_moved_are_those_of_the_files", "", |_| {
        // `SM_FOLDER` may be on a disk of its own.
        let folder = std::env::var_os("SM_FOLDER").map_or_else(std::env::temp_dir, Into::into);
        let file = folder.join(format!("sm-moved-{}", std::process::id()));
        let mut sample = Sample::new(&format!("writes={}", file.display()));
        let mut watch = Watch::new(SECOND);
        let of = watch.find(sample.id()).unwrap();
        watch.until(SECOND * 9, "a first rate", |hub, now| {
            let list = hub.processes.shown(now).value().unwrap();
            let it = list.all.iter().find(|p| p.id.is(&of.id)).unwrap();
            it.moved.value().is_some()
        });
        sample.tell("go");
        let (mut last, mut sum, mut idle) = (watch.hub.processes.read_at(), 0., 0);
        watch.until(SECOND * 180, "the file", |hub, now| {
            let at = hub.processes.read_at();
            if at != last {
                let list = hub.processes.shown(now).value().unwrap();
                let now = list.all.iter().find(|p| p.id.is(&of.id)).unwrap();
                let moved = now.moved.value().unwrap();
                sum += moved * (at - last).as_secs_f64();
                last = at;
                idle = if moved == 0. && sum > 0. { idle + 1 } else { 0 };
            }
            idle >= 2
        });
        sample.hears("ready");
        let real = 2. * sample::megabytes() as f64 * f64::from(1 << 20);
        println!("{sum} against {real}");
        assert!((sum - real).abs() / real < 0.05);
        std::fs::remove_file(&file).unwrap();
    });
}

/// SM-REQ-316, for the network: not what the specification asks for, but what there is to be had (C12). It only says how
/// much Windows counts.
#[test]
#[ignore = "tells, and proves nothing"]
fn how_much_of_the_network_windows_counts() {
    alone("how_much_of_the_network_windows_counts", "", |_| {
        for block in [4 << 10, 64 << 10, 256 << 10, 1 << 20] {
            let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let at = port.local_addr().unwrap().port();
            let mut sample = Sample::new(&format!("sends={at}|{block}"));
            let mut watch = Watch::new(SECOND);
            let of = watch.find(sample.id()).unwrap();
            let reads = std::thread::spawn(move || {
                let mut from = port.accept().unwrap().0;
                std::io::copy(&mut from, &mut std::io::sink()).unwrap()
            });
            sample.tell("go");
            let (mut last, mut sum, mut after) = (watch.hub.processes.read_at(), 0., 0);
            watch.until(SECOND * 30, "the bytes", |hub, now| {
                let at = hub.processes.read_at();
                if at != last {
                    let list = hub.processes.shown(now).value().unwrap();
                    let now = list.all.iter().find(|p| p.id.is(&of.id)).unwrap();
                    sum += now.moved.value().unwrap() * (at - last).as_secs_f64();
                    last = at;
                    after += u32::from(reads.is_finished());
                }
                after >= 2
            });
            let sent = reads.join().unwrap() as f64;
            println!(
                "{block} bytes at a time: {:.1}% of {sent} counted",
                sum / sent * 100.
            );
        }
    });
}

/// What the drivers say, beside what Windows' own counters do: for whoever compares them by eye.
#[test]
#[ignore = "tells, and proves nothing"]
fn what_the_devices_say_of_themselves() {
    let mut watch = Watch::new(SECOND);
    watch.updates(4);
    let (hub, now) = (&watch.hub, Instant::now());
    let processors = hub.processors.shown(now).value().unwrap();
    println!("{:?} {:?}", processors.chip, processors.clock);
    for disk in hub.disks(now).value().unwrap() {
        println!("disk {:?}", disk.shown.map(|d| d.temperature));
    }
    let cards = hub.cards(now).value().unwrap();
    for card in &cards {
        let Shown::Value(load) = card.shown else {
            println!("card {:?}", card.shown.map(|_| ()));
            continue;
        };
        println!("card {:?} {:?} {:?}", load.about, load.usage, load.engines);
        println!("  {:?} {} {}", load.sensors, load.dedicated, load.shared);
        let mut all: Vec<_> = load.processes.iter().collect();
        all.sort_by_key(|(_, had)| std::cmp::Reverse(had.dedicated.value()));
        let sum: u64 = all
            .iter()
            .filter_map(|(_, had)| had.dedicated.value())
            .sum();
        println!("  of the processes together {sum}");
        for (id, had) in all.iter().take(8) {
            println!("  {} {had:?}", id.pid);
        }
    }
    let list = hub.processes.shown(now).value().unwrap();
    let traffic = list
        .all
        .iter()
        .map(|p| (hub.traffic_of(&p.id, now), p.id.pid));
    let (known, other): (Vec<_>, Vec<_>) = traffic.partition(|(t, _)| t.value().is_some());
    let busy: Vec<_> = known
        .iter()
        .filter(|(t, _)| *t != Shown::Value(0.))
        .collect();
    println!(
        "traffic of {}, not of {}: {busy:?}",
        known.len(),
        other.len()
    );
}

/// SM-REQ-108, of the readings alone and without the window: all of them every second, for 20 seconds.
#[test]
#[ignore = "tells, and proves nothing"]
fn what_all_the_readings_take() {
    let mut watch = Watch::new(SECOND);
    watch.updates(4);
    let (began, was) = (Instant::now(), time(std::process::id()));
    watch.updates(20);
    let took = (time(std::process::id()) - was) / began.elapsed().as_secs_f64();
    let threads = std::thread::available_parallelism().unwrap().get() as f64;
    let of = watch.list().all.len();
    println!(
        "{:.2}% of one processor, {:.3}% of all, with {of} processes",
        took * 100.,
        took / threads * 100.
    );
}

/// SM-REQ-310 and 312: half of the processors at work, some of the readings a second late.
#[test]
#[ignore = "half of the processors for 80 seconds"]
fn half_of_the_processors_is_half() {
    alone("half_of_the_processors_is_half", "", |wishes| {
        let all_of_them = std::thread::available_parallelism().unwrap().get();
        let many = (all_of_them / 2).max(1);
        let sample = Sample::new(&format!("busy={many}"));
        for (every, long) in [(1, 30), (5, 45)] {
            let mut watch = Watch::new(SECOND * every);
            let mut all = Vec::new();
            let (mut last, began) = (None, Instant::now());
            // Other work on this computer takes some of the half away: what Windows says of the process is the measure.
            let before = time(sample.id());
            watch.watch(SECOND * long, |hub, now| {
                let at = hub.processes.read_at();
                if last.replace(at) == Some(at) {
                    return;
                }
                let list = hub.processes.shown(now).value();
                let of = list.and_then(|l| l.all.iter().find(|p| p.id.pid == sample.id()));
                all.extend(of.and_then(|p| p.processor.value()));
                // Every third one.
                let is_late = began.elapsed().as_secs() / u64::from(every) % 3 == 1;
                let _ = std::fs::remove_file(wishes.0.join("processes-late"));
                if is_late {
                    wishes.wish("processes-late");
                }
            });
            let mean = all.iter().sum::<f64>() / all.len() as f64;
            let real = (time(sample.id()) - before) / began.elapsed().as_secs_f64();
            let real = real / all_of_them as f64;
            println!(
                "every {every} s: {mean:.4} against {real:.4}, of {} readings, {all:.3?}",
                all.len()
            );
            assert!((mean - real).abs() <= 0.02, "{mean} against {real}");
            // Otherwise it was not what is to be looked at.
            let half = many as f64 / all_of_them as f64;
            assert!(real > half * 0.7, "it had only {real} of {half}");
            // Less may be so. More is what a late reading would look like.
            let most = many as f64 / all_of_them as f64 + 0.05;
            assert!(all.iter().all(|a| *a < most), "{all:?}");
        }
    });
}

/// The seconds all its threads have worked.
fn time(pid: u32) -> f64 {
    let mut times = [FILETIME::default(); 4];
    let [made, ended, kernel, user] = &mut times;
    // SAFETY: places that outlive the call; the handle is closed once.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).unwrap();
        GetProcessTimes(process, made, ended, kernel, user).unwrap();
        let _ = CloseHandle(process);
    }
    let ticks = |t: &FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    (ticks(&times[2]) + ticks(&times[3])) as f64 / 1e7
}

// --- many of them ---

fn handles() -> u32 {
    let mut count = 0;
    // SAFETY: a place that outlives the call.
    unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) }.unwrap();
    count
}

/// SM-EDGE-306.
#[test]
#[ignore = "2,000 processes"]
fn two_thousand_processes_are_read_within_a_second() {
    alone(
        "two_thousand_processes_are_read_within_a_second",
        "",
        |wishes| {
            let mut watch = Watch::new(SECOND);
            let there = watch.list().all.len();
            let made: Vec<Made> = (there..2000).map(|_| Made::new()).collect();
            let ids: HashSet<u32> = made.iter().map(Made::id).collect();
            wishes.wish("reads");
            watch.updates(8);
            let list = watch.list();
            let found = list.all.iter().filter(|p| ids.contains(&p.id.pid)).count();
            assert_eq!(found, made.len());
            let has_cards = watch.hub.cards(Instant::now()).value();
            let has_cards = !has_cards.expect("a list of cards").is_empty();
            let text = std::fs::read_to_string(wishes.0.join("reads.txt")).expect("what was read");
            let until = std::time::UNIX_EPOCH.elapsed().unwrap().as_micros();
            let mut began = HashMap::new();
            let mut longest: BTreeMap<String, u128> = BTreeMap::new();
            for line in text.lines() {
                let parts: Vec<&str> = line.split(' ').collect();
                let at: u128 = parts[0].parse().unwrap();
                let of = (parts[1].to_owned(), parts[3].to_owned());
                if parts[2] == "begins" {
                    began.insert(of, at);
                } else if let Some(from) = began.remove(&of) {
                    let long = longest.entry(of.0).or_insert(0);
                    *long = at.saturating_sub(from).max(*long);
                }
            }
            println!(
                "{} processes, the longest readings in us: {longest:?}",
                list.all.len()
            );
            for source in SOURCES.iter().filter(|s| has_cards || **s != "cards") {
                let long = longest.get(*source);
                let long = long.unwrap_or_else(|| panic!("no reading of {source} has ended"));
                assert!(*long < 1_000_000, "{source}: {long} us");
            }
            assert!(longest.values().all(|l| *l < 1_000_000));
            // What was asked last may still be on its way.
            for (of, from) in &began {
                let long = until.saturating_sub(*from);
                assert!(long < 1_000_000, "{of:?} has not ended after {long} us");
            }
        },
    );
}

/// SM-EDGE-307.
#[test]
#[ignore = "3,000 processes in a minute"]
fn processes_that_come_and_go_leave_nothing() {
    alone("processes_that_come_and_go_leave_nothing", "", |_| {
        let mut watch = Watch::new(SECOND);
        watch.updates(8);
        let before = handles();
        let made = std::thread::spawn(|| {
            let began = Instant::now();
            for n in 0..3000 {
                drop(Made::new());
                let due = Duration::from_millis(20) * n;
                std::thread::sleep(due.saturating_sub(began.elapsed()));
            }
            began.elapsed()
        });
        let mut most = 0;
        watch.until(SECOND * 90, "3,000", |_, _| {
            most = most.max(handles());
            made.is_finished()
        });
        let took = made.join().unwrap();
        watch.watch(SECOND * 30, |_, _| {});
        let after = handles();
        println!("3,000 in {took:?}; handles {before}, at most {most}, after 30 s {after}");
        assert!(after.abs_diff(before) <= 50);
    });
}
