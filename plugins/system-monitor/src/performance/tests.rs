//! What the page says of a computer that is made up, over minutes that do not pass.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::*;
use crate::metrics::computer::{Network, Processors};
use crate::metrics::sys::card::{About, Engine, Kind as Of, Sensors};
use crate::metrics::sys::computer::Running;
use crate::metrics::sys::plug::{By, Card, Disk as There};
use crate::processes::copy::{self, Names};
use crate::source::LIMIT;

pub const SECOND: Duration = Duration::from_secs(1);
const GAP: Duration = Duration::from_secs(6);
const K: f64 = 1024.;

/// What every number of a device is now.
#[derive(Clone, Copy, Debug)]
pub enum Now {
    /// A share, and the same times 1 MB as a rate.
    Is(f64),
    None(Lack),
    /// It was asked and says nothing.
    Hangs,
}

pub struct Computer {
    pub hub: Hub,
    pub model: Model,
    pub began: Instant,
    pub disks: Vec<There>,
    pub volumes: Vec<(char, Option<Vec<usize>>)>,
    pub names: Vec<String>,
    pub networks: Vec<(u64, String, bool)>,
    pub cards: Vec<Card>,
    /// What each of them measures.
    pub sensors: Shown<Sensors>,
    /// How many logical processors each group has, and None for one that cannot be read.
    pub groups: Vec<Option<usize>>,
    /// The first disk and the first card do not answer.
    pub is_first_silent: bool,
}

pub fn outside(text: &str) -> Outside {
    let units: Vec<u16> = text.encode_utf16().collect();
    Outside::new(&units, crate::metrics::outside::SHORT)
}

fn plugged(n: usize) -> Plugged {
    Plugged {
        path: format!(r"\\?\disk{n}"),
        since: n as u64,
    }
}

pub fn disk(n: usize) -> There {
    There {
        plugged: plugged(n),
        mark: None,
        by: By::Now,
    }
}

fn card(n: usize, name: &str) -> Card {
    Card {
        plugged: Plugged {
            path: format!("card{n}"),
            since: 0,
        },
        node: String::new(),
        number: n as u64,
        name: outside(name),
        by: By::Now,
    }
}

impl Computer {
    pub fn usual() -> Computer {
        let network = |n: u64, name: &str, is| (n, name.to_owned(), is);
        Computer {
            hub: Hub::new(SECOND, || {}),
            model: Model::default(),
            began: Instant::now(),
            disks: vec![disk(0), disk(1)],
            volumes: vec![('C', Some(vec![0]))],
            names: vec!["Alpha".into(), "Beta".into()],
            networks: vec![network(1, "Ethernet", true), network(2, "vEthernet", false)],
            cards: vec![card(1, "Card One")],
            sensors: Shown::Unavailable(Lack::Unused),
            groups: vec![Some(2)],
            is_first_silent: false,
        }
    }

    pub fn at(&self, second: u32) -> Instant {
        self.began + SECOND * second
    }

    /// All of it is read at that second, and shown a little later.
    pub fn read(&mut self, second: u32, now: Now) {
        self.read_with(second, |_| now, GAP);
    }

    /// Each class may be at something else.
    pub fn read_with(&mut self, second: u32, now: impl Fn(Class) -> Now, gap: Duration) {
        let at = self.at(second);
        let hub = &mut self.hub;
        let shown = |now| match now {
            Now::Is(n) => Shown::Value(n),
            Now::None(lack) => Shown::Unavailable(lack),
            Now::Hangs => Shown::Reading,
        };
        let mega = |now| shown(now).map(|n| n * K * K);

        match now(Class::Processors) {
            Now::Hangs => hub.processors.hang(at),
            now => {
                let of = |count: &Option<usize>| vec![shown(now); count.unwrap_or(0)];
                let all = match self.groups.contains(&None) {
                    true => Shown::Unavailable(Lack::Denied),
                    false => shown(now),
                };
                let each = self.groups.iter().map(of).collect();
                let processors = Processors {
                    all,
                    each,
                    clock: Shown::Unavailable(Lack::NotProvided),
                    warmth: Shown::Unavailable(Lack::NotProvided),
                    chip: Arc::default(),
                };
                hub.processors.give(Ok(processors), at, gap);
            }
        }
        match now(Class::Memory) {
            Now::Hangs => hub.memory.hang(at),
            Now::None(lack) => hub.memory.give(Err(lack), at, gap),
            Now::Is(n) => {
                let total = 1 << 34;
                let used = (n * total as f64) as u64;
                let memory = Memory {
                    total,
                    available: total - used,
                    committed: used,
                    limit: total,
                    running: Running {
                        processes: 168,
                        threads: 2431,
                        up: SECOND * 22_320,
                    },
                };
                hub.memory.give(Ok(memory), at, gap);
            }
        }
        match now(Class::Battery) {
            Now::Hangs => hub.battery.hang(at),
            now => {
                let battery = Battery {
                    percent: shown(now).map(|n| (n * 100.) as u8),
                    charge: Shown::Value(Charge::Charging),
                };
                hub.battery.give(Ok(Some(battery)), at, gap);
            }
        }
        match now(Class::Network) {
            Now::Hangs => hub.network.hang(at),
            Now::None(lack) => hub.network.give(Err(lack), at, gap),
            now => {
                let of = |(key, name, is_hardware): &(u64, String, bool)| Network {
                    key: (*key, 0),
                    name: outside(name),
                    kind: outside(""),
                    is_hardware: *is_hardware,
                    received: mega(now),
                    sent: mega(now).map(|n| n / 2.),
                };
                let each: Vec<_> = self.networks.iter().map(of).collect();
                let of = |part: fn(&Network) -> Shown<f64>| {
                    let all = each.iter().filter(|n| n.is_hardware).map(part);
                    crate::metrics::rate::sum(all)
                };
                let networks = Networks {
                    received: of(|n| n.received),
                    sent: of(|n| n.sent),
                    each: each.clone(),
                };
                hub.network.give(Ok(networks), at, gap);
            }
        }
        let volume = |letter: &char| Volume {
            letter: *letter,
            device: format!("volume {letter}"),
            path: None,
        };
        let volumes = self.volumes.iter().map(|(l, _)| volume(l)).collect();
        hub.give_devices(self.disks.clone(), volumes, self.cards.clone(), at, gap);
        for (letter, on) in &self.volumes {
            let space = Space {
                size: Shown::Value(1 << 40),
                free: Shown::Value(1 << 39),
                format: Some("NTFS"),
            };
            let on = on
                .as_ref()
                .map(|on| on.iter().map(|n| plugged(*n)).collect());
            hub.give_volume(*letter, space, on, at, gap);
        }
        let is_silent = |n: usize| self.is_first_silent && n == 0;
        for (n, of) in self.disks.iter().enumerate() {
            let source = hub.disk(&of.plugged);
            let now = match is_silent(n) {
                true => Now::Hangs,
                false => now(Class::Disk),
            };
            if matches!(now, Now::Hangs) {
                source.hang(at);
                continue;
            }
            let name = self.names.get(of.plugged.since as usize);
            let disk = Disk {
                bus: Some(17),
                revision: None,
                number: Shown::Value(0),
                name: match name {
                    Some(name) => Shown::Value(outside(name)),
                    None => Shown::Unavailable(Lack::Denied),
                },
                own: Shown::Value(Outside::default()),
                kind: Shown::Value(Kind::SolidState),
                size: Shown::Value(1 << 40),
                read: mega(now),
                written: mega(now).map(|n| n / 2.),
                active: shown(now),
                temperature: Shown::Unavailable(Lack::Unused),
            };
            source.give(Ok(disk), at, gap);
        }
        for (n, of) in self.cards.iter().enumerate() {
            let source = hub.card(&of.plugged);
            match now(Class::Card) {
                _ if is_silent(n) => source.hang(at),
                Now::Hangs => source.hang(at),
                Now::None(lack) => source.give(Err(lack), at, gap),
                Now::Is(n) => {
                    let load = Load {
                        is_software: false,
                        about: Arc::new(About {
                            kind: Of::Unsaid,
                            engines: vec![Engine::Draw, Engine::Decode],
                            dedicated: Some(8 << 30),
                            shared: None,
                        }),
                        usage: Shown::Value(n),
                        engines: vec![
                            (Engine::Draw, Shown::Value(n)),
                            (Engine::Decode, Shown::Value(n / 2.)),
                        ],
                        sensors: self.sensors,
                        dedicated: (n * 1e9) as u64,
                        shared: (n * 1e8) as u64,
                        processes: Default::default(),
                    };
                    source.give(Ok(load), at, gap);
                }
            }
        }
        self.look(at);
    }

    pub fn look(&mut self, at: Instant) {
        self.model.note(&self.hub, at);
        self.model.look(&self.hub, at);
    }

    /// The list, as it is read.
    pub fn list(&self, with_virtual: bool) -> Vec<String> {
        let rows = self.model.rows(with_virtual).into_iter();
        rows.map(|row| match row {
            Entry::Class(class) => format!("[{}]", class.name().text()),
            Entry::Note(_, text) => format!("({text})"),
            Entry::Virtual(count) => format!("+{count}"),
            Entry::Item(id) => self.name(id),
        })
        .collect()
    }

    /// Without the marks that keep it apart from what is beside it.
    fn name(&self, id: u32) -> String {
        self.model
            .plain_name(id)
            .replace(['\u{2068}', '\u{2069}'], "")
    }

    pub fn find(&self, name: &str) -> &Item {
        let all = self.model.items.iter();
        let mut found = all.filter(|i| self.name(i.id) == name);
        found
            .next()
            .unwrap_or_else(|| panic!("{name}: {:?}", self.list(true)))
    }

    fn fact(&self, name: &str, fact: &str) -> String {
        let facts = &self.find(name).facts;
        let fact = facts.iter().find(|f| f.name == fact);
        text(&fact.unwrap_or_else(|| panic!("{facts:?}")).cell)
    }
}

fn text(cell: &Cell) -> String {
    copy::cell(cell, &Names::default()).text
}

/// In seconds since it began, and None for a gap.
fn told(computer: &Computer, item: &Item, line: usize) -> Vec<(u32, u32, Option<f64>)> {
    let stretches = computer.model.stretches(item, line, KEPT);
    let second = |at: Instant| at.duration_since(computer.began).as_secs() as u32;
    let all = stretches.iter();
    all.map(|s| (second(s.from), second(s.to), s.what.ok().map(|v| v.value)))
        .collect()
}

#[test]
fn the_order_is_the_same_whatever_the_load_is_and_what_is_new_comes_last() {
    let mut computer = Computer::usual();
    computer.read(0, Now::Is(0.1));
    let list = [
        "处理器",
        "内存",
        "[磁盘]",
        "Alpha",
        "Beta",
        "[网络]",
        "网络合计",
        "Ethernet",
        "+1",
        "[显卡]",
        "Card One",
        "[电池]",
        "电池",
    ];
    assert_eq!(computer.list(false), list);
    let first = computer.model.chosen().unwrap();
    assert_eq!(first.key, Key::Processors);

    // It is the first by all that Windows says of it, and comes last all the same.
    let beta = computer.find("Beta").id;
    assert!(computer.model.choose(beta));
    computer.disks.insert(0, disk(2));
    computer.names.push("Gamma".into());
    computer.networks.push((0, "WLAN".into(), true));
    for second in 1..5 {
        computer.read(second, Now::Is(f64::from(second % 2)));
    }
    let list = computer.list(true);
    assert_eq!(&list[3..6], ["Alpha", "Beta", "Gamma"]);
    assert_eq!(
        &list[7..12],
        ["网络合计", "Ethernet", "WLAN", "+1", "vEthernet"]
    );
    assert_eq!(computer.model.chosen().unwrap().id, beta);
}

/// The first of the automatic checks of SPEC 06, without the window: `tests/performance.rs` has it with one.
#[test]
fn whoever_answers_first_the_order_and_the_numbers_are_the_same() {
    let mut computer = Computer::usual();
    computer.volumes.clear();
    computer.names = vec!["Same".into(); 2];
    computer.cards = vec![card(1, "Card"), card(2, "Card")];
    computer.is_first_silent = true;
    computer.read(0, Now::Is(0.5));
    let list = computer.list(true);
    assert!(!list
        .iter()
        .any(|n| n.contains("Card") || n.contains("Same")));
    for class in ["[磁盘]", "[显卡]"] {
        let at = list.iter().position(|n| n == class).unwrap();
        assert_eq!(list[at + 1], "(读取中)");
    }
    computer.is_first_silent = false;
    computer.read(1, Now::Is(0.5));
    // What the second said while it had to wait is in its curve.
    for name in ["Same（2）", "Card（2）"] {
        assert_eq!(told(&computer, computer.find(name), 0).len(), 2);
    }
    let list = computer.list(false);
    for name in ["Same", "Card"] {
        let of: Vec<_> = list.iter().filter(|n| n.contains(name)).collect();
        assert_eq!(of, [&format!("{name}（1）"), &format!("{name}（2）")]);
    }

    // One that never answers keeps the others waiting only until that is known.
    let mut computer = Computer::usual();
    computer.cards = vec![card(1, "Card One"), card(2, "Card Two")];
    computer.is_first_silent = true;
    computer.read(0, Now::Is(0.5));
    computer.read(5, Now::Is(0.5));
    let list = computer.list(false);
    assert!(list.contains(&"Card One".into()) && list.contains(&"Card Two".into()));
}

/// Only its first answer says that it is not a card but a part of Windows. Nobody has seen it before that.
#[test]
fn what_turns_out_to_be_no_card_is_never_shown_or_told_of() {
    let mut computer = Computer::usual();
    computer.cards = vec![card(1, "Card"), card(2, "Card")];
    computer.is_first_silent = true;
    computer.read(0, Now::Is(0.5));
    computer.cards.remove(0);
    computer.is_first_silent = false;
    computer.read(1, Now::Is(0.5));
    let list = computer.list(true);
    let cards = list.iter().filter(|n| n.contains("Card"));
    assert_eq!(cards.collect::<Vec<_>>(), ["Card"]);
    assert_eq!(computer.model.take_told(), None);
    let is_card = |i: &&Item| i.class() == Class::Card;
    assert_eq!(computer.model.items.iter().filter(is_card).count(), 1);
}

/// SM-REQ-613: that there is none is said only when Windows says so.
#[test]
fn that_there_is_no_battery_is_said_only_when_that_is_known() {
    let mut computer = Computer::usual();
    let last = |computer: &Computer| computer.list(false).pop().unwrap();
    let but = |now| {
        move |class| match class {
            Class::Battery => now,
            _ => Now::Is(0.5),
        }
    };
    computer.read_with(0, but(Now::Hangs), GAP);
    assert_eq!(last(&computer), "(读取中)");
    computer.read_with(5, but(Now::Hangs), GAP);
    let silent = last(&computer);
    assert!(silent.contains("无法取得"), "{silent}");
    computer
        .hub
        .battery
        .give(Err(Lack::Denied), computer.at(6), GAP);
    computer.look(computer.at(6));
    assert!(last(&computer).contains("无法取得"));
    computer.hub.battery.give(Ok(None), computer.at(7), GAP);
    computer.look(computer.at(7));
    assert_eq!(last(&computer), format!("({})", words::NO_BATTERY.text()));
    // Once there is one, it says itself what is the matter.
    computer.read(8, Now::Is(0.5));
    computer
        .hub
        .battery
        .give(Err(Lack::Denied), computer.at(9), GAP);
    computer.look(computer.at(9));
    let list = computer.list(false);
    assert_eq!(list[list.len() - 2..], ["[电池]", "电池"]);
}

/// It stays as long as it is chosen, and what was read of it does not (SM-EDGE-601, SM-REQ-630).
#[test]
fn of_one_that_is_gone_no_more_than_ten_minutes_are_kept_either() {
    let mut computer = Computer::usual();
    computer.read(0, Now::Is(0.5));
    let alpha = computer.find("Alpha").id;
    computer.model.choose(alpha);
    (1..=10).for_each(|n| computer.read(n, Now::Is(0.5)));
    computer.disks.remove(0);
    let values = |computer: &Computer| {
        let all = told(computer, computer.find("Alpha"), 0);
        all.iter().filter(|s| s.2.is_some()).count()
    };
    (11..=606)
        .step_by(5)
        .for_each(|n| computer.read(n, Now::Is(0.5)));
    assert_eq!(values(&computer), 4);
    (611..=700)
        .step_by(5)
        .for_each(|n| computer.read(n, Now::Is(0.5)));
    assert_eq!(values(&computer), 0);
    assert_eq!(computer.find("Alpha").main, [Part::State(State::Gone)]);
}

#[test]
fn a_gap_is_a_gap_in_every_curve_and_nothing_is_nothing() {
    let mut computer = Computer::usual();
    let unknown = Now::None(Lack::Unknown);
    for second in 0..=20 {
        computer.read(second, Now::Is(0.5));
    }
    (21..=40).for_each(|n| computer.read(n, Now::Is(0.)));
    (41..=60).for_each(|n| computer.read(n, unknown));
    computer.read(61, Now::Is(0.25));
    computer.read(62, unknown);
    (63..=82).for_each(|n| computer.read(n, Now::Hangs));
    let ids: Vec<u32> = computer.model.items.iter().map(|i| i.id).collect();
    for id in &ids {
        // All sources were asked and are silent for longer than they may be.
        let item = computer.model.get(*id).unwrap();
        let why = State::Unavailable(Lack::NoAnswer);
        let main = &item.main;
        assert!(main.contains(&Part::State(why)), "{:?}: {main:?}", item.key);
        assert!(item
            .now
            .iter()
            .all(|now| *now == Some(Why::Lack(Lack::NoAnswer))));
    }
    // It comes at last, and says nothing of the time before.
    computer.read(83, unknown);
    (84..=90).for_each(|n| computer.read(n, Now::Is(0.5)));

    let mut curves = 0;
    for id in ids {
        let item = computer.model.get(id).unwrap();
        for chart in computer.model.charts(item, View::Each) {
            for (line, name) in &chart.lines {
                curves += 1;
                let all = told(&computer, item, *line);
                let what = format!("{:?} {name}", item.key);
                let gaps: Vec<_> = all.iter().filter(|s| s.2.is_none()).collect();
                assert_eq!(gaps, [&(40, 60, None), &(61, 83, None)], "{what}");
                let values: Vec<_> = all.iter().filter_map(|s| Some((s.1, s.2?))).collect();
                let at = |n: u32| values.iter().find(|v| v.0 == n).unwrap().1;
                assert_eq!(values.len(), 41 + 1 + 7, "{what}");
                assert!((21..=40).all(|n| at(n) == 0.), "{what}");
                let (high, alone) = (at(0), at(61));
                assert!(
                    high > 0. && (alone * 2. - high).abs() < high * 1e-6,
                    "{what}"
                );
                assert!((84..=90).all(|n| at(n) == high), "{what}");

                let stretches = computer.model.stretches(item, *line, KEPT);
                let top = chart.axis.top(high);
                let plot = plot::plot(&stretches, KEPT, computer.model.at(), 600., top);
                assert_eq!(plot.runs.len(), 3, "{what}");
                assert_eq!(plot.runs[1].len(), 1, "one value is a point: {what}");
                assert_eq!(plot.gaps.len(), 2, "{what}");

                let summary = computer.model.summary(item, &stretches, KEPT);
                assert_eq!(summary.range, Some((0., high)), "{what}");
                assert_eq!(summary.gaps, SECOND * 42, "{what}");
                let summary = summary_text(&summary, chart.axis);
                let end = "，缺口共 42 秒，已记录 1 分 30 秒";
                assert!(summary.ends_with(end), "{summary}");
                assert!(summary.starts_with("最低 0"), "{summary}");
            }
        }
    }
    assert_eq!(curves, 2 + 2 + 2 * 3 + 3 * 2 + 4);
}

#[test]
fn a_curve_that_is_all_gap_says_so_and_never_0() {
    let mut computer = Computer::usual();
    (0..70).for_each(|n| computer.read(n, Now::None(Lack::Asleep)));
    let item = computer.find("Card One");
    let stretches = computer.model.stretches(item, 0, SECOND * 60);
    let summary = computer.model.summary(item, &stretches, SECOND * 60);
    assert_eq!(summary_text(&summary, Axis::Share), "没有数值");
    assert_eq!(text(&item.main), "无法取得");
    let copied = computer.model.copied(item, SECOND * 60, View::Whole);
    let copied: Vec<_> = copied.iter().map(text).collect();
    assert_eq!(copied[0], "Card One");
    let range = "曲线范围：最近 1 分钟";
    let at = copied.iter().position(|line| line == range).unwrap();
    // What there is now, and each of the three lines.
    let without = |line: &String| line.contains("无法取得") && !line.contains('0');
    assert!(at > 1 && copied[1..at].iter().all(without), "{copied:?}");
    assert_eq!(copied.len() - at, 1 + 3);
    for line in &copied[at + 1..] {
        assert!(line.ends_with("：没有数值"), "{copied:?}");
    }
}

#[test]
fn the_values_are_all_of_one_reading_and_written_as_they_should_be() {
    let mut computer = Computer::usual();
    computer.read(0, Now::Is(0.004));
    computer.read(1, Now::Is(0.004));
    assert_eq!(text(&computer.find("处理器").main), "小于 1%");
    assert_eq!(computer.fact("Alpha", "活动时间"), "小于 1%");
    assert_eq!(computer.fact("Alpha", "读取"), "4.1 KB/s");
    assert_eq!(computer.fact("Ethernet", "接收"), "4.1 KB/s（33.6 Kbps）");
    assert_eq!(
        text(&computer.find("Ethernet").main),
        "收 4.1 KB/s  发 2.0 KB/s"
    );
    assert_eq!(
        computer.fact("Alpha", "磁盘区 C:"),
        "总容量 1.0 TB  剩余 512 GB"
    );
    assert_eq!(computer.fact("Beta", "磁盘区"), "没有盘符");
    assert_eq!(computer.fact("内存", "总量"), "16.0 GB");
    computer.read(2, Now::Is(0.));
    assert_eq!(text(&computer.find("处理器").main), "0%");
    assert_eq!(computer.fact("Ethernet", "接收"), "0 KB/s（0 Kbps）");
    assert_eq!(text(&computer.find("电池").main), "0%  正在充电");
    // Each says for itself what it lacks (SM-REQ-614).
    let is_disk = |class| match class {
        Class::Disk => Now::None(Lack::Asleep),
        _ => Now::Is(0.996),
    };
    computer.read_with(3, is_disk, GAP);
    assert_eq!(text(&computer.find("处理器").main), "100%");
    assert_eq!(computer.fact("Alpha", "读取"), "无法取得");
    assert_eq!(computer.fact("Alpha", "容量"), "1.0 TB");
    for name in ["处理器", "Alpha", "Ethernet", "Card One"] {
        let item = computer.find(name);
        for (line, now) in item.now.iter().enumerate() {
            let last = computer.model.stretches(item, line, KEPT).pop().unwrap();
            assert_eq!(last.what.is_err(), now.is_some(), "{name}");
            assert_eq!(last.to, computer.at(3), "{name}");
        }
    }
}

#[test]
fn a_card_has_a_curve_for_each_engine_and_says_what_it_does_not_measure() {
    let mut computer = Computer::usual();
    computer.sensors = Shown::Value(Sensors {
        temperature: Some(52.),
        clock: Some(1_863_000_000),
        ..Sensors::default()
    });
    computer.read(0, Now::Is(0.5));
    computer.read(1, Now::Is(0.5));
    let item = computer.find("Card One");
    let face = (text(&item.face.title), item.face.side.clone());
    assert_eq!(face, ("GPU 0".to_owned(), Some("独显".into())));
    assert_eq!(text(&item.face.model), "Card One");
    assert_eq!(text(&item.main), "50% · 52 °C");
    for (fact, said) in [
        ("专用显存", "477 MB / 8.0 GB"),
        ("温度", "52 °C"),
        ("核心频率", "1,863 MHz"),
        ("视频解码", "25%"),
        ("功耗", "无法取得"),
    ] {
        assert_eq!(computer.fact("Card One", fact), said, "{fact}");
    }
    let names = |view| -> Vec<String> {
        let charts = computer.model.charts(item, view);
        charts.iter().map(|c| c.name.to_string()).collect()
    };
    let memory = ["专用显存", "共享显存"];
    assert_eq!(names(View::Whole), [&["使用率"], &memory[..]].concat());
    assert_eq!(
        names(View::Each),
        [&["3D", "视频解码"], &memory[..]].concat()
    );
    let decode = View::Engine(Engine::Decode);
    assert_eq!(names(decode), [&["视频解码"], &memory[..]].concat());
    let of_decode = &computer.model.charts(item, decode)[0];
    let line = of_decode.lines[0].0;
    assert_eq!(told(&computer, item, line).pop(), Some((0, 1, Some(0.25))));
    let copied = computer.model.copied(item, SECOND * 60, decode);
    assert!(copied.iter().any(|l| text(l) == "3D：50%"), "{copied:?}");

    // What is kept of the engines can be seen although the card does not answer now.
    computer.read(2, Now::None(Lack::NoAnswer));
    let item = computer.find("Card One");
    let charts = computer.model.charts(item, View::Each);
    let names: Vec<_> = charts.iter().map(|c| c.name.to_string()).collect();
    assert_eq!(names, [&["3D", "视频解码"], &memory[..]].concat());
    assert_eq!(computer.fact("Card One", "视频解码"), "无法取得");

    // And none of what it measures is left out when that cannot be asked.
    computer.sensors = Shown::Unavailable(Lack::NoAnswer);
    computer.read(3, Now::Is(0.5));
    let all = "温度、核心频率、功耗";
    assert_eq!(computer.fact("Card One", all), "无法取得");
}

#[test]
fn what_is_unplugged_stays_only_as_long_as_it_is_chosen() {
    let mut computer = Computer::usual();
    computer.names = vec!["Same".into(), "Same".into(), "Same".into()];
    computer.read(0, Now::Is(0.5));
    assert_eq!(computer.list(false)[3..5], ["Same（1）", "Same（2）"]);
    let first = computer.find("Same（1）").id;
    computer.model.choose(first);
    computer.read(1, Now::Is(0.5));

    computer.disks.remove(0);
    computer.read(5, Now::Is(0.5));
    assert!(computer.model.take_told().unwrap().ends_with("（1）"));
    assert_eq!(computer.model.take_told(), None, "it is said once");
    let item = computer.find("Same（1）");
    assert_eq!(item.main, [Part::State(State::Gone)]);
    assert_eq!(computer.fact("Same（1）", "读取"), "已移除或已中断");
    assert_eq!(computer.fact("Same（1）", "容量"), "1.0 TB");
    assert_eq!(told(&computer, item, 0).last(), Some(&(1, 5, None)));
    // Another of that name is another one, with a number of its own and nothing of the past.
    computer.disks.push(disk(2));
    computer.read(65, Now::Is(0.5));
    assert_eq!(
        computer.list(false)[3..6],
        ["Same（1）", "Same（2）", "Same（3）"]
    );
    let third = computer.find("Same（3）");
    assert_eq!(told(&computer, third, 0), [(65, 65, Some(0.5))]);
    let second = computer.find("Same（2）").id;
    computer.model.choose(second);
    assert_eq!(computer.list(false)[3..5], ["Same（2）", "Same（3）"]);

    // One that nobody had chosen goes at once; the very same goes on where it was.
    let ethernet = computer.networks.remove(0);
    computer.read(66, Now::Is(0.5));
    assert_eq!(computer.model.take_told(), None);
    assert!(!computer.list(true).contains(&"Ethernet".to_owned()));
    computer.networks.push(ethernet);
    computer.read(70, Now::Is(0.5));
    let all = told(&computer, computer.find("Ethernet"), 0);
    assert_eq!(all[all.len() - 2], (65, 70, None));
    assert_eq!(all.last().unwrap().2, Some(0.5 * K * K));
}

#[test]
fn without_hardware_the_network_has_no_sum_and_that_is_not_0() {
    let mut computer = Computer::usual();
    computer.read(0, Now::Is(0.5));
    assert_eq!(computer.fact("网络合计", "接收"), "512 KB/s（4.2 Mbps）");
    computer.networks.remove(0);
    computer.read(1, Now::Is(0.5));
    assert_eq!(
        text(&computer.find("网络合计").main),
        "没有已连接的硬件接口"
    );
    assert_eq!(
        told(&computer, computer.find("网络合计"), 0),
        [(0, 0, Some(0.5 * K * K)), (0, 1, None),]
    );
    assert_eq!(computer.list(true)[6..9], ["网络合计", "+1", "vEthernet"]);
    // Without any there is nothing to be chosen.
    computer.networks.clear();
    computer.cards.clear();
    computer.read(2, Now::Is(0.5));
    assert_eq!(
        computer.list(true)[5..9],
        [
            "[网络]",
            "(没有检测到已连接的网络接口)",
            "[显卡]",
            "(没有检测到显卡)",
        ]
    );
}

#[test]
fn a_volume_is_where_it_is_and_nothing_is_said_of_one_that_is_not_known() {
    let mut computer = Computer::usual();
    computer.volumes = vec![('C', Some(vec![0])), ('D', Some(vec![0, 1]))];
    computer.read(0, Now::Is(0.5));
    let on_both = "总容量 1.0 TB  剩余 512 GB，同一个磁盘区也在：";
    assert_eq!(
        computer.fact("Alpha", "磁盘区 D:"),
        format!("{on_both}Beta")
    );
    assert_eq!(
        computer.fact("Beta", "磁盘区 D:"),
        format!("{on_both}Alpha")
    );
    assert!(computer.model.lost().is_empty());
    computer.volumes = vec![('C', Some(vec![0])), ('E', None)];
    computer.read(1, Now::Is(0.5));
    assert_eq!(computer.model.lost()[0].name, "磁盘区 E:");
    assert_eq!(
        computer.fact("Beta", "磁盘区"),
        "没有能确认在这个磁盘上的磁盘区"
    );
}

#[test]
fn processors_have_their_groups_and_one_that_cannot_be_read_leaves_a_gap_in_all() {
    let mut computer = Computer::usual();
    computer.groups = vec![Some(2), Some(2)];
    computer.read(0, Now::Is(0.5));
    let names = |computer: &Computer| -> Vec<String> {
        let charts = computer.model.charts(computer.find("处理器"), View::Each);
        charts.iter().map(|c| c.name.to_string()).collect()
    };
    let all = [
        "群组 0 处理器 0",
        "群组 0 处理器 1",
        "群组 1 处理器 0",
        "群组 1 处理器 1",
    ];
    assert_eq!(names(&computer), all);
    computer.groups[1] = None;
    computer.read(1, Now::Is(0.5));
    assert_eq!(
        names(&computer),
        all,
        "they are still there, and cannot be read"
    );
    let item = computer.find("处理器");
    assert_eq!(text(&item.main), "无法取得");
    let last = |line| told(&computer, item, line).pop().unwrap();
    assert_eq!(last(0), (0, 1, None));
    assert_eq!((last(1), last(2)), ((0, 1, Some(0.5)), (0, 1, Some(0.5))));
    assert_eq!((last(3), last(4)), ((0, 1, None), (0, 1, None)));
    let denied = Some(Why::Lack(Lack::Denied));
    assert_eq!(item.now, [denied, None, None, denied, denied]);
}

#[test]
fn what_is_copied_is_without_what_is_the_persons_own() {
    let mut computer = Computer::usual();
    computer.names[0] = "Disk of PC-7 at 10.0.0.7".into();
    computer.names[1] = "PC-7 too".into();
    computer.volumes = vec![('D', Some(vec![0, 1]))];
    computer.read(0, Now::Is(0.5));
    computer.read(1, Now::None(Lack::Denied));
    let names = Names {
        computers: vec!["PC-7".into()],
        ..Names::default()
    };
    let item = computer.find("Disk of PC-7 at 10.0.0.7");
    let copied = copy::lines(
        &computer.model.copied(item, SECOND * 60, View::Whole),
        &names,
    );
    let lines: Vec<&str> = copied.text.split("\r\n").collect();
    assert_eq!(
        lines,
        [
            "Disk of <电脑名称> at <IP 地址>",
            "活动时间：无法取得",
            "读取：无法取得",
            "写入：无法取得",
            "温度：无法取得",
            "类型：固态硬盘",
            "容量：1.0 TB",
            "磁盘区 D:：总容量 1.0 TB  剩余 512 GB，同一个磁盘区也在：<电脑名称> too",
            "曲线范围：最近 1 分钟",
            "活动时间：最低 50%，最高 50%，缺口共 1 秒，已记录 1 秒",
            "读取：最低 512 KB/s，最高 512 KB/s，缺口共 1 秒，已记录 1 秒",
            "写入：最低 256 KB/s，最高 256 KB/s，缺口共 1 秒，已记录 1 秒",
        ]
    );
    assert_eq!(copied.replaced, 3);
}

#[test]
fn another_interval_leaves_no_gap_and_no_more_than_ten_minutes_are_kept() {
    let mut computer = Computer::usual();
    (0..=60).for_each(|n| computer.read(n, Now::Is(0.5)));
    // Nobody looked, and it was read every five seconds (SM-REQ-618).
    computer.read_with(65, |_| Now::Is(0.5), SECOND * 5 + LIMIT);
    let all = told(&computer, computer.find("处理器"), 0);
    assert!(all.iter().all(|s| s.2.is_some()));
    assert_eq!((all.len(), all[61]), (62, (60, 65, Some(0.5))));
    for n in (70..=1000).step_by(5) {
        computer.read_with(n, |_| Now::Is(0.5), SECOND * 5 + LIMIT);
    }
    let item = computer.find("处理器");
    let all = told(&computer, item, 0);
    assert!(all.iter().all(|s| s.2.is_some()));
    assert_eq!(all.len(), 120);
    assert_eq!((all[0].0, all.last().unwrap().1), (400, 1000));
}

#[test]
fn many_devices_are_quickly_there() {
    let mut computer = Computer::usual();
    computer.groups = vec![Some(64); 4];
    computer.disks = (0..32).map(disk).collect();
    computer.names = (0..32).map(|n| format!("Disk {n}")).collect();
    computer.networks = (0..64)
        .map(|n| (n, format!("Network {n}"), n % 2 == 0))
        .collect();
    (0..=600).for_each(|n| computer.read(n, Now::Is(0.5)));
    let rows = computer.model.rows(true);
    let count = rows.iter().filter(|r| matches!(r, Entry::Item(_))).count();
    assert_eq!(count, 2 + 32 + 1 + 64 + 1 + 1);
    let item = computer.find("处理器");
    let began = Instant::now();
    let charts = computer.model.charts(item, View::Each);
    assert_eq!(charts.len(), 256);
    for chart in charts {
        let stretches = computer.model.stretches(item, chart.lines[0].0, KEPT);
        assert_eq!(stretches.len(), 601);
    }
    // Without optimization it is many times slower than it is.
    assert!(
        began.elapsed() < Duration::from_millis(500),
        "{:?}",
        began.elapsed()
    );
}

#[test]
fn what_is_read_no_more_is_told_in_either_language() {
    let mut computer = Computer::usual();
    computer.names = vec!["Alpha".into(), "Beta".into(), "Gamma".into()];
    computer.read(0, Now::Is(0.5));
    let first = computer.find("Alpha").id;
    computer.model.choose(first);
    let stopped = computer.model.clone();
    computer.disks.remove(0);
    computer.read(5, Now::Is(0.5));
    assert!(computer.find("Alpha").gone.is_some());
    for model in [&stopped, &computer.model] {
        let all = || {
            let each = model.items.iter().flat_map(|i| {
                let facts = i.facts.iter();
                let facts = facts.map(|f| format!("{}: {}", f.name, text(&f.cell)));
                [text(&i.face.title), text(&i.main)]
                    .into_iter()
                    .chain(facts)
            });
            each.collect::<Vec<_>>()
        };
        let (here, there) = (all(), lang::with(Lang::En, all));
        assert_eq!(here.len(), there.len());
        assert!(here.iter().any(|line| lang::has_chinese(line)));
        assert!(
            !there.iter().any(|line| lang::has_chinese(line)),
            "{there:#?}"
        );
    }
}
