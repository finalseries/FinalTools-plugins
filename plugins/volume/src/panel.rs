//! The panel: a line for the device, one for each program on it, and the devices to choose from when there are several.
//!
//! What the person set shows at once and stays until Windows has done it, so that a look at the volumes from a moment
//! before does not throw the slider back. The programs keep their places while the panel is open, so that nothing moves
//! under the pointer: those playing when it opened first, by name; later ones below.

use std::collections::HashMap;
use std::sync::mpsc::Sender;

use ft_plugin_guest::core::ui::{Event, Kind, ListRow, Node, TextStyle, Tree, MAX_ROWS};
use ft_plugin_guest::Remote;

use crate::mixer::{Change, Device, Done, Order, Program};

/// Programs shown at once; the rest is on the next pages.
pub const MAX_PROGRAMS: usize = 100;

pub struct Panel {
    remote: Remote,
    orders: Sender<Order>,
    found: Found,
    /// A device may be there that was not found.
    missing: bool,
    /// What is typed after the keyword, in lower case.
    filter: String,
    /// The device the person chose; the default one until then.
    chosen: Option<u32>,
    /// The programs of each device in their places, as they were when last known.
    places: HashMap<u32, Vec<Program>>,
    /// The device that is shown.
    shown: Option<u32>,
    /// The page of programs, from 0.
    page: usize,
    /// The volumes the person set, by id.
    asked: HashMap<u32, Asked>,
    /// What could not be changed, until the person does the next thing.
    failed: Option<What>,
    /// The number of the last wish for each.
    wished: HashMap<What, u64>,
    /// The number of the last wish.
    last: u64,
    drawn: Option<Tree>,
    closed: bool,
}

enum Found {
    NotYet,
    /// Windows does not answer.
    Nothing,
    Devices(Vec<Device>),
}

/// What may be changed, with its id.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum What {
    Percent(u32),
    Mute(u32),
}

struct Asked {
    number: u64,
    percent: i32,
    /// Where the volume was right after Windows did this. While it is there, what the person set is shown: a device may have
    /// so few steps that several numbers are the same to it, and the keys go on from the one that is shown.
    left: Option<i32>,
}

impl Panel {
    pub fn new(remote: Remote, orders: Sender<Order>) -> Panel {
        Panel {
            remote,
            orders,
            found: Found::NotYet,
            missing: false,
            filter: String::new(),
            chosen: None,
            places: HashMap::new(),
            shown: None,
            page: 0,
            asked: HashMap::new(),
            failed: None,
            wished: HashMap::new(),
            last: 0,
            drawn: None,
            closed: false,
        }
    }

    /// Nothing is drawn from here on: the next tree would be the next panel's.
    pub fn close(&mut self) {
        self.closed = true;
    }

    /// What a look at the volumes found, after what was `done`.
    pub fn found(&mut self, devices: Option<Vec<Device>>, done: &Done) {
        let percent = |d: &Device, id| {
            let program = |p: &Program| (p.id == id && p.known).then_some(p.percent);
            if d.id == id {
                Some(d.percent)
            } else {
                d.programs.iter().find_map(program)
            }
        };
        let now = |id| devices.iter().flatten().find_map(|d| percent(d, id));
        for (id, at) in &done.set {
            if let Some(asked) = self.asked.get_mut(id) {
                asked.left = *at;
            }
        }
        self.asked.retain(|id, asked| {
            let Some(now) = now(*id) else {
                // Gone, or only without an answer.
                let whole = |d: &Device| d.whole && d.programs.iter().all(|p| p.known);
                let there = done.missing || !devices.iter().flatten().all(whole);
                return there && (asked.number > done.through || asked.left.is_some());
            };
            asked.number > done.through || asked.left == Some(now)
        });
        let set = done.set.iter();
        let set = set.map(|(id, at)| (What::Percent(*id), at.is_some()));
        let muted = done.muted.iter().map(|(id, took)| (What::Mute(*id), *took));
        for (what, took) in set.chain(muted) {
            // The person tried again meanwhile, and that is still to come.
            let old = self.wished.get(&what).is_some_and(|n| *n > done.through);
            if !took && !old {
                self.failed = Some(what);
            } else if took && self.failed == Some(what) {
                self.failed = None;
            }
        }
        self.missing = done.missing;
        let there = devices.iter().flatten();
        if !done.missing {
            let ids: Vec<u32> = there.clone().map(|d| d.id).collect();
            self.places.retain(|id, _| ids.contains(id));
        }
        for device in there {
            place(self.places.entry(device.id).or_default(), device);
        }
        self.found = devices.map_or(Found::Nothing, Found::Devices);
        self.draw();
    }

    pub fn filter(&mut self, text: &str) {
        let filter = text.trim().to_lowercase();
        if filter != self.filter {
            (self.filter, self.page) = (filter, 0);
        }
        self.draw();
    }

    pub fn event(&mut self, event: Event) {
        self.failed = None;
        match event {
            Event::Slid { id, value, .. } => {
                if let Some(id) = number(&id, "volume.") {
                    let number = self.ask(id, Change::Percent(value));
                    let asked = Asked {
                        number,
                        percent: value,
                        left: None,
                    };
                    self.asked.insert(id, asked);
                }
            }
            Event::Clicked { id } if id == "page.next" => self.page += 1,
            Event::Clicked { id } if id == "page.back" => {
                self.page = self.page.saturating_sub(1);
            }
            Event::Clicked { id } => {
                if let Some(id) = number(&id, "mute.") {
                    self.ask(id, Change::Muted(true));
                } else if let Some(id) = number(&id, "unmute.") {
                    self.ask(id, Change::Muted(false));
                }
            }
            Event::RowClicked { row, .. } => self.chosen = number(&row, "device."),
            _ => {}
        }
        self.draw();
    }

    fn ask(&mut self, id: u32, change: Change) -> u64 {
        self.last += 1;
        let number = self.last;
        let what = match change {
            Change::Percent(_) => What::Percent(id),
            Change::Muted(_) => What::Mute(id),
        };
        self.wished.insert(what, number);
        let _ = self.orders.send(Order::Set { id, change, number });
        number
    }

    pub fn draw(&mut self) {
        if self.closed {
            return;
        }
        let tree = self.tree();
        if self.drawn.as_ref() != Some(&tree) {
            self.remote.ui(tree.clone());
            self.drawn = Some(tree);
        }
    }

    /// Of what is shown.
    fn name(&self, what: What) -> Option<&str> {
        let (What::Percent(id) | What::Mute(id)) = what;
        let programs = self.places.values().flatten().find(|p| p.id == id);
        let device = || match &self.found {
            Found::Devices(devices) => devices.iter().find(|d| d.id == id),
            _ => None,
        };
        programs
            .map(|p| p.name.as_str())
            .or_else(|| device().map(|d| d.name.as_str()))
    }

    fn tree(&mut self) -> Tree {
        let mut lines = Vec::new();
        match &self.found {
            Found::NotYet => lines.push(hint("state", "正在读取音量…")),
            Found::Nothing => lines.push(hint("state", "读取不到 Windows 的音量，正在重试…")),
            Found::Devices(devices) => {
                let is = |id| devices.iter().find(|d| Some(d.id) == id);
                let chosen = is(self.chosen);
                // No other takes the place of one that may be there still: its slider would be under the person's hand.
                let may_be_gone = self.chosen.is_none() || !self.missing;
                let default = || devices.iter().find(|d| d.default && may_be_gone);
                let only = || {
                    devices
                        .first()
                        .filter(|_| devices.len() == 1 && !self.missing)
                };
                let shown = chosen.or_else(default).or_else(only);
                match shown {
                    None if self.missing => {
                        lines.push(hint("state", "读取不到要显示的播放设备，正在重试…"));
                    }
                    None if devices.is_empty() => lines.push(hint("state", "没有可用的播放设备")),
                    None => lines.push(hint("state", "请选一个播放设备")),
                    Some(device) => {
                        if self.shown.replace(device.id) != Some(device.id) {
                            self.page = 0;
                        }
                        lines.push(line(
                            &self.asked,
                            device.id,
                            &device.name,
                            device.percent,
                            Some(device.muted),
                        ));
                        lines.push(node("under-device", Kind::Divider));
                        programs(
                            &mut lines,
                            self.places.get(&device.id).map_or(&[], Vec::as_slice),
                            device.whole,
                            &self.filter,
                            &mut self.page,
                            &self.asked,
                        );
                    }
                }
                if devices.len() > 1 || (shown.is_none() && !devices.is_empty()) {
                    lines.push(node("over-devices", Kind::Divider));
                    lines.push(hint("choose", "播放设备"));
                    let rows = devices
                        .iter()
                        .take(MAX_ROWS)
                        .map(|d| row(d, shown.is_some_and(|s| s.id == d.id)));
                    lines.push(node(
                        "devices",
                        Kind::List {
                            rows: rows.collect(),
                        },
                    ));
                }
            }
        }
        if let Some(name) = self.failed.and_then(|what| self.name(what)) {
            lines.push(hint("failed", &format!("没能更改「{name}」，请再试一次")));
        }
        Tree {
            root: node("all", Kind::Column { children: lines }),
        }
    }
}

/// Gives the programs of `device` their places: the ones that have one keep it until they are gone, which is not known
/// while the device's are not all there. Until then what gives no answer stays as it was.
fn place(places: &mut Vec<Program>, device: &Device) {
    let there = |id: u32| device.programs.iter().find(|p| p.id == id);
    places.retain(|p| !device.whole || there(p.id).is_some());
    for p in places.iter_mut() {
        match there(p.id).filter(|now| now.known) {
            Some(now) => *p = now.clone(),
            None => p.known = false,
        }
    }
    let has = |p: &Program| places.iter().any(|old| old.id == p.id);
    let mut new: Vec<Program> = device
        .programs
        .iter()
        .filter(|p| !has(p))
        .cloned()
        .collect();
    new.sort_by_cached_key(|p| (p.system, !p.playing, p.name.to_lowercase(), p.id));
    places.extend(new);
}

fn programs(
    lines: &mut Vec<Node>,
    places: &[Program],
    whole: bool,
    filter: &str,
    page: &mut usize,
    asked: &HashMap<u32, Asked>,
) {
    let fits = |p: &&Program| p.name.to_lowercase().contains(filter);
    let fitting: Vec<&Program> = places.iter().filter(fits).collect();
    let pages = fitting.len().div_ceil(MAX_PROGRAMS).max(1);
    *page = (*page).min(pages - 1);
    for p in fitting.iter().skip(*page * MAX_PROGRAMS).take(MAX_PROGRAMS) {
        let muted = p.known.then_some(p.muted);
        lines.push(line(asked, p.id, &p.name, p.percent, muted));
    }
    if places.is_empty() && !whole {
        lines.push(hint("none", "有应用读取不到，正在重试…"));
    } else if places.is_empty() {
        lines.push(hint("none", "没有应用在这个设备上播放声音"));
    } else if fitting.is_empty() {
        lines.push(hint("none", "没有匹配的应用"));
    } else if pages > 1 {
        let button = |id: &str, label: &str, enabled| {
            let label = label.into();
            node(id, Kind::Button { label, enabled })
        };
        let children = vec![
            hint(
                "page",
                &format!("第 {} / {pages} 页，共 {} 个应用", *page + 1, fitting.len()),
            ),
            button("page.back", "上一页", *page > 0),
            button("page.next", "下一页", *page + 1 < pages),
        ];
        lines.push(node("pages", Kind::Row { children }));
    }
}

/// The number in a component's id.
fn number(id: &str, of: &str) -> Option<u32> {
    id.strip_prefix(of)?.parse().ok()
}

fn node(id: &str, kind: Kind) -> Node {
    Node {
        id: id.into(),
        kind,
    }
}

fn hint(id: &str, text: &str) -> Node {
    let style = TextStyle::Hint;
    node(
        id,
        Kind::Text {
            text: text.into(),
            style,
        },
    )
}

/// `muted` is None for what gives no answer now: nothing can be done to it until it does.
fn line(
    asked: &HashMap<u32, Asked>,
    id: u32,
    name: &str,
    percent: i32,
    muted: Option<bool>,
) -> Node {
    let style = TextStyle::Body;
    let slider = Kind::Slider {
        value: asked.get(&id).map_or(percent, |a| a.percent),
        min: 0,
        max: 100,
        step: 1,
        shown: true,
        unit: "%".into(),
        enabled: muted.is_some(),
    };
    // The button's id says what it does, so that a press made just as the sound was muted elsewhere is not turned into the
    // opposite: that button is gone, and the press with it.
    let (does, label) = match muted {
        Some(true) => ("unmute", "恢复"),
        Some(false) => ("mute", "静音"),
        None => ("wait", "重试中"),
    };
    let button = Kind::Button {
        label: label.into(),
        enabled: muted.is_some(),
    };
    let children = vec![
        node(
            &format!("name.{id}"),
            Kind::Text {
                text: name.into(),
                style,
            },
        ),
        node(&format!("volume.{id}"), slider),
        node(&format!("{does}.{id}"), button),
    ];
    node(&format!("line.{id}"), Kind::Row { children })
}

fn row(device: &Device, shown: bool) -> ListRow {
    let right = match (shown, device.default) {
        (true, true) => "正在显示 · 默认",
        (true, false) => "正在显示",
        (false, true) => "默认",
        (false, false) => "",
    };
    ListRow {
        id: format!("device.{}", device.id),
        icon: None,
        title: device.name.clone(),
        subtitle: String::new(),
        right: right.into(),
        buttons: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_plugin_guest::core::protocol::FromPlugin;
    use ft_plugin_guest::{sent, Host};
    use std::sync::mpsc::{channel, Receiver};

    fn program(id: u32, name: &str, percent: i32, playing: bool) -> Program {
        Program {
            id,
            name: name.into(),
            percent,
            muted: false,
            playing,
            system: name == "系统声音",
            known: true,
        }
    }

    fn device(id: u32, name: &str, default: bool, programs: Vec<Program>) -> Device {
        Device {
            id,
            name: name.into(),
            default,
            percent: 60,
            muted: false,
            programs,
            whole: true,
        }
    }

    fn speakers(web: i32) -> Vec<Device> {
        let programs = vec![
            program(2, "系统声音", 100, true),
            program(3, "Notes", 50, false),
            program(4, "web", web, true),
            program(5, "Music", 80, true),
        ];
        vec![device(1, "扬声器", true, programs)]
    }

    fn panel() -> (Panel, Receiver<Order>) {
        let (tx, rx) = channel();
        (Panel::new(Host::default().remote(), tx), rx)
    }

    fn found(p: &mut Panel, devices: Option<Vec<Device>>, through: u64) {
        p.found(devices, &done(through, vec![], false));
    }

    fn done(through: u64, set: Vec<(u32, Option<i32>)>, missing: bool) -> Done {
        Done {
            through,
            set,
            muted: Vec::new(),
            missing,
        }
    }

    /// The last tree sent since the call before, as lines of text.
    fn drawn() -> Option<Vec<String>> {
        let last = sent().pop()?.0;
        let FromPlugin::Ui { tree } = last else {
            panic!("{last:?}")
        };
        assert_eq!(tree.check(), Ok(()));
        let Kind::Column { children } = tree.root.kind else {
            panic!()
        };
        Some(children.iter().map(said).collect())
    }

    fn said(node: &Node) -> String {
        match &node.kind {
            Kind::Row { children } => children.iter().map(said).collect::<Vec<_>>().join(" "),
            Kind::Text { text, .. } => text.clone(),
            Kind::Slider {
                value,
                unit,
                enabled,
                ..
            } => {
                let off = if *enabled { "" } else { " off" };
                format!("{value}{unit}{off}")
            }
            Kind::Button { label, enabled } => {
                let off = if *enabled { "" } else { " off" };
                format!("[{label} {}{off}]", node.id)
            }
            Kind::Divider => "---".into(),
            Kind::List { rows } => rows
                .iter()
                .map(|r| format!("{}<{}>", r.title, r.right))
                .collect(),
            other => panic!("{other:?}"),
        }
    }

    fn slid(id: u32, value: i32) -> Event {
        Event::Slid {
            id: format!("volume.{id}"),
            value,
            done: false,
        }
    }

    fn clicked(id: &str) -> Event {
        Event::Clicked { id: id.into() }
    }

    #[test]
    fn the_programs_that_play_come_first_and_keep_their_places() {
        let (mut p, _rx) = panel();
        p.draw();
        assert_eq!(drawn().unwrap(), ["正在读取音量…"]);
        found(&mut p, Some(speakers(40)), 0);
        assert_eq!(
            drawn().unwrap(),
            [
                "扬声器 60% [静音 mute.1]",
                "---",
                "Music 80% [静音 mute.5]",
                "web 40% [静音 mute.4]",
                "Notes 50% [静音 mute.3]",
                "系统声音 100% [静音 mute.2]",
            ]
        );
        // Nothing new is nothing sent.
        found(&mut p, Some(speakers(40)), 0);
        assert_eq!(drawn(), None);
        // One stops, one goes, one comes and one is muted.
        let mut now = speakers(40);
        now[0].programs = vec![
            program(3, "Notes", 50, true),
            program(5, "Music", 80, false),
            program(6, "A", 10, true),
        ];
        now[0].programs[0].muted = true;
        found(&mut p, Some(now), 0);
        let names = [
            "Music 80% [静音 mute.5]",
            "Notes 50% [恢复 unmute.3]",
            "A 10% [静音 mute.6]",
        ];
        assert_eq!(drawn().unwrap()[2..], names);
        // One that only gave no answer comes back to its place, one that was gone comes last.
        let mut two = speakers(40);
        two[0].programs = vec![program(3, "Notes", 50, true), program(6, "A", 10, true)];
        let mut three = two.clone();
        three[0].programs.push(program(5, "Music", 80, true));
        let names = |p: &Panel| p.places[&1].iter().map(|p| p.id).collect::<Vec<_>>();
        let mut part = two.clone();
        part[0].whole = false;
        found(&mut p, Some(part), 0);
        found(&mut p, Some(three.clone()), 0);
        assert_eq!(names(&p), [5, 3, 6]);
        found(&mut p, Some(two), 0);
        found(&mut p, Some(three), 0);
        assert_eq!(names(&p), [3, 6, 5]);
    }

    #[test]
    fn a_number_that_was_set_stays_until_it_is_done() {
        let (mut p, rx) = panel();
        found(&mut p, Some(speakers(40)), 0);
        let web = |shown: &[String]| shown[3].clone();
        p.event(slid(4, 55));
        assert_eq!(web(&drawn().unwrap()), "web 55% [静音 mute.4]");
        p.event(slid(4, 70));
        p.event(clicked("mute.4"));
        let set = |change, number| Order::Set {
            id: 4,
            change,
            number,
        };
        let wishes = [
            set(Change::Percent(55), 1),
            set(Change::Percent(70), 2),
            set(Change::Muted(true), 3),
        ];
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), wishes);
        assert_eq!(web(&drawn().unwrap()), "web 70% [静音 mute.4]");
        // Seen before it was done, or when only the first of them was.
        found(&mut p, Some(speakers(40)), 0);
        found(&mut p, Some(speakers(55)), 1);
        assert_eq!(drawn(), None);
        // Then it is what Windows says.
        found(&mut p, Some(speakers(70)), 3);
        assert_eq!(drawn(), None);
        found(&mut p, Some(speakers(69)), 3);
        assert_eq!(web(&drawn().unwrap()), "web 69% [静音 mute.4]");
    }

    #[test]
    fn a_device_with_fewer_steps_keeps_the_number_it_was_set_to() {
        let (mut p, _rx) = panel();
        let at = |percent| {
            let mut now = speakers(40);
            now[0].percent = percent;
            Some(now)
        };
        found(&mut p, at(60), 0);
        p.event(slid(1, 61));
        assert_eq!(drawn().unwrap()[0], "扬声器 61% [静音 mute.1]");
        let set = |through, at| done(through, vec![(1, at)], false);
        p.found(at(60), &set(1, Some(60)));
        found(&mut p, at(60), 1);
        assert_eq!(drawn(), None);
        // From there on it is another's change that shows.
        found(&mut p, at(62), 1);
        assert_eq!(drawn().unwrap()[0], "扬声器 62% [静音 mute.1]");
        // However few steps it has, the next key goes on from the number that is shown.
        for (number, asked) in (63..=66).enumerate() {
            p.event(slid(1, asked));
            drawn();
            p.found(at(62), &set(number as u64 + 2, Some(62)));
            found(&mut p, at(62), number as u64 + 2);
            assert_eq!(drawn(), None, "{asked}%");
        }
        // Near it, but only because Windows did not take it.
        found(&mut p, at(2), 5);
        p.event(slid(1, 0));
        assert_eq!(drawn().unwrap()[0], "扬声器 0% [静音 mute.1]");
        p.found(at(2), &set(6, None));
        assert_eq!(drawn().unwrap()[0], "扬声器 2% [静音 mute.1]");
        // Or because another changed it before it was looked at.
        p.event(slid(1, 0));
        assert_eq!(drawn().unwrap()[0], "扬声器 0% [静音 mute.1]");
        p.found(at(2), &set(7, Some(0)));
        assert_eq!(drawn().unwrap()[0], "扬声器 2% [静音 mute.1]");
    }

    #[test]
    fn a_number_windows_did_not_take_goes_back() {
        let (mut p, _rx) = panel();
        found(&mut p, Some(speakers(40)), 0);
        p.event(slid(4, 90));
        found(&mut p, Some(speakers(40)), 1);
        assert_eq!(drawn().unwrap()[3], "web 40% [静音 mute.4]");
        // Nor is it remembered for a program that comes back.
        p.event(slid(4, 90));
        found(&mut p, Some(vec![device(1, "扬声器", true, vec![])]), 1);
        assert_eq!(drawn().unwrap()[2..], ["没有应用在这个设备上播放声音"]);
        found(&mut p, Some(speakers(40)), 1);
        assert!(drawn()
            .unwrap()
            .contains(&"web 40% [静音 mute.4]".to_string()));
    }

    #[test]
    fn each_device_keeps_the_places_of_its_programs() {
        let (mut p, _rx) = panel();
        let two = |web: bool| {
            let one = vec![program(4, "web", 1, web), program(5, "Music", 2, !web)];
            let other = vec![program(8, "web", 3, true)];
            Some(vec![
                device(1, "扬声器", true, one),
                device(7, "耳机", false, other),
            ])
        };
        let choose = |p: &mut Panel, id: u32| {
            p.event(Event::RowClicked {
                list: "devices".into(),
                row: format!("device.{id}"),
            });
            drawn().unwrap()[2..4].to_vec()
        };
        found(&mut p, two(true), 0);
        let first = drawn().unwrap()[2..4].to_vec();
        assert_eq!(first, ["web 1% [静音 mute.4]", "Music 2% [静音 mute.5]"]);
        assert_eq!(choose(&mut p, 7)[0], "web 3% [静音 mute.8]");
        // Now the other one plays.
        found(&mut p, two(false), 0);
        assert_eq!(choose(&mut p, 1), first);
        // A device that is gone is forgotten, not one that only gives no answer.
        let one = || two(true).map(|d| d[1..].to_vec());
        p.found(one(), &done(0, vec![], true));
        assert_eq!(p.places.len(), 2);
        found(&mut p, one(), 0);
        assert_eq!(p.places.len(), 1);
    }

    #[test]
    fn it_says_what_could_not_be_changed() {
        let (mut p, _rx) = panel();
        found(&mut p, Some(speakers(40)), 0);
        let before = drawn().unwrap();
        let muted = |id, took, through| Done {
            muted: vec![(id, took)],
            ..done(through, vec![], false)
        };
        let failed = |id| muted(id, false, 9);
        for (id, name) in [(4, "web"), (1, "扬声器")] {
            p.event(clicked(&format!("mute.{id}")));
            p.found(Some(speakers(40)), &failed(id));
            // Below the rest, so that nothing moves.
            let shown = drawn().unwrap();
            assert_eq!(shown[..6], before);
            assert_eq!(shown[6..], [format!("没能更改「{name}」，请再试一次")]);
            // Until the next try.
            found(&mut p, Some(speakers(40)), 9);
            assert_eq!(drawn(), None);
            p.event(clicked(&format!("mute.{id}")));
            assert_eq!(drawn().unwrap(), before);
        }
        // The person tried again before it was told, and that is what counts.
        p.event(clicked("mute.4"));
        let last = p.last;
        p.event(clicked("mute.4"));
        p.found(Some(speakers(40)), &muted(4, false, last));
        assert_eq!(drawn(), None);
        p.found(Some(speakers(40)), &muted(4, false, last + 1));
        assert_eq!(drawn().unwrap().len(), 7);
        // Another kind of change says nothing of it.
        p.found(
            Some(speakers(40)),
            &done(last + 1, vec![(4, Some(40))], false),
        );
        assert_eq!(drawn(), None);
        p.found(Some(speakers(40)), &muted(4, true, last + 1));
        assert_eq!(drawn().unwrap(), before);
        // Of one that is gone there is nothing to say.
        p.found(Some(speakers(40)), &failed(77));
        assert_eq!(drawn(), None);
    }

    #[test]
    fn what_is_typed_picks_the_programs() {
        let (mut p, _rx) = panel();
        p.filter(" WEB ");
        found(&mut p, Some(speakers(40)), 0);
        assert_eq!(drawn().unwrap()[2..], ["web 40% [静音 mute.4]"]);
        p.filter("nothing");
        assert_eq!(drawn().unwrap()[2..], ["没有匹配的应用"]);
        p.filter("");
        assert_eq!(drawn().unwrap().len(), 6);
        // All of the same name, which no word tells apart.
        let many = |n: usize| {
            let programs = (10..10 + n as u32).map(|id| program(id, "未知应用", 1, true));
            Some(vec![device(1, "扬声器", true, programs.collect())])
        };
        found(&mut p, many(2 * MAX_PROGRAMS + 1), 0);
        let shown = drawn().unwrap();
        assert_eq!(shown.len(), 2 + MAX_PROGRAMS + 1);
        assert_eq!(shown[2], "未知应用 1% [静音 mute.10]");
        assert_eq!(
            shown.last().unwrap(),
            "第 1 / 3 页，共 201 个应用 [上一页 page.back off] [下一页 page.next]"
        );
        p.event(clicked("page.next"));
        assert_eq!(drawn().unwrap()[2], "未知应用 1% [静音 mute.110]");
        p.event(clicked("page.next"));
        let last = [
            "未知应用 1% [静音 mute.210]",
            "第 3 / 3 页，共 201 个应用 [上一页 page.back] [下一页 page.next off]",
        ];
        assert_eq!(drawn().unwrap()[2..], last);
        p.event(clicked("page.next"));
        assert_eq!(drawn(), None);
        p.event(clicked("page.back"));
        assert_eq!(drawn().unwrap()[2], "未知应用 1% [静音 mute.110]");
        // Fewer, and other words, are begun where there is something.
        found(&mut p, many(3), 0);
        assert_eq!(drawn().unwrap().len(), 5);
        found(&mut p, many(2 * MAX_PROGRAMS), 0);
        p.event(clicked("page.next"));
        p.filter("应用");
        assert_eq!(drawn().unwrap()[2], "未知应用 1% [静音 mute.10]");
    }

    #[test]
    fn with_several_devices_the_person_chooses() {
        let (mut p, _rx) = panel();
        let two = |default: u32| {
            let mut two = speakers(40);
            two[0].default = default == 1;
            two.push(device(7, "耳机", default == 7, vec![]));
            two
        };
        found(&mut p, Some(two(1)), 0);
        assert_eq!(
            drawn().unwrap()[6..],
            ["---", "播放设备", "扬声器<正在显示 · 默认>耳机<>"]
        );
        // The default one is followed until the person chooses.
        found(&mut p, Some(two(7)), 0);
        assert_eq!(drawn().unwrap()[0], "耳机 60% [静音 mute.7]");
        p.event(Event::RowClicked {
            list: "devices".into(),
            row: "device.1".into(),
        });
        let shown = drawn().unwrap();
        assert_eq!(shown[0], "扬声器 60% [静音 mute.1]");
        assert_eq!(shown.last().unwrap(), "扬声器<正在显示>耳机<默认>");
        found(&mut p, Some(two(7)), 0);
        assert_eq!(drawn(), None);
        // Of several with no default one none is picked for the person.
        let (mut q, _rx) = panel();
        found(&mut q, Some(two(0)), 0);
        assert_eq!(
            drawn().unwrap(),
            ["请选一个播放设备", "---", "播放设备", "扬声器<>耳机<>"]
        );
        q.event(Event::RowClicked {
            list: "devices".into(),
            row: "device.7".into(),
        });
        assert_eq!(drawn().unwrap()[0], "耳机 60% [静音 mute.7]");
        // Gone, and the default one is there.
        found(&mut p, Some(two(7).split_off(1)), 0);
        assert_eq!(
            drawn().unwrap(),
            [
                "耳机 60% [静音 mute.7]",
                "---",
                "没有应用在这个设备上播放声音"
            ]
        );
    }

    #[test]
    fn it_says_so_when_there_is_nothing_and_is_silent_once_closed() {
        let (mut p, _rx) = panel();
        found(&mut p, None, 0);
        assert_eq!(drawn().unwrap(), ["读取不到 Windows 的音量，正在重试…"]);
        found(&mut p, Some(vec![]), 0);
        assert_eq!(drawn().unwrap(), ["没有可用的播放设备"]);
        p.close();
        found(&mut p, Some(speakers(40)), 0);
        p.filter("a");
        assert_eq!(drawn(), None);
    }

    #[test]
    fn no_other_device_takes_the_place_of_one_that_gives_no_answer() {
        let missing = |p: &mut Panel, devices| p.found(Some(devices), &done(0, vec![], true));
        let other = || vec![device(7, "耳机", false, vec![])];
        let wait = "读取不到要显示的播放设备，正在重试…";
        // The default one.
        let (mut p, _rx) = panel();
        missing(&mut p, other());
        assert_eq!(drawn().unwrap(), [wait, "---", "播放设备", "耳机<>"]);
        // There is none.
        found(&mut p, Some(other()), 0);
        assert_eq!(drawn().unwrap()[0], "耳机 60% [静音 mute.7]");
        // The chosen one.
        let mut two = speakers(40);
        two.extend(other());
        found(&mut p, Some(two), 0);
        p.event(Event::RowClicked {
            list: "devices".into(),
            row: "device.7".into(),
        });
        missing(&mut p, speakers(40));
        assert_eq!(drawn().unwrap(), [wait, "---", "播放设备", "扬声器<默认>"]);
        found(&mut p, Some(speakers(40)), 0);
        assert_eq!(drawn().unwrap()[0], "扬声器 60% [静音 mute.1]");
        // None at all.
        missing(&mut p, vec![]);
        assert_eq!(drawn().unwrap(), [wait]);
    }

    #[test]
    fn a_program_that_gives_no_answer_stays_where_and_as_it_was() {
        let (mut p, _rx) = panel();
        found(&mut p, Some(speakers(40)), 0);
        p.event(slid(4, 55));
        let before = drawn().unwrap();
        assert_eq!(before[3], "web 55% [静音 mute.4]");
        // The first one is left out, and of the second one only a silent session is there.
        let mut part = speakers(0);
        part[0].programs.pop();
        part[0].whole = false;
        (part[0].programs[2].known, part[0].programs[2].muted) = (false, true);
        p.found(Some(part.clone()), &done(1, vec![(4, Some(55))], false));
        let mut now = before.clone();
        now[2] = "Music 80% off [重试中 wait.5 off]".into();
        now[3] = "web 55% off [重试中 wait.4 off]".into();
        assert_eq!(drawn().unwrap(), now);
        p.filter("music");
        assert_eq!(drawn().unwrap()[2..], [now[2].clone()]);
        p.filter("");
        drawn();
        // What was refused for that goes back.
        p.event(slid(4, 90));
        assert_eq!(drawn().unwrap()[3], "web 90% off [重试中 wait.4 off]");
        found(&mut p, Some(part.clone()), 2);
        assert_eq!(drawn().unwrap()[3], "web 40% off [重试中 wait.4 off]");
        // Both are there again.
        found(&mut p, Some(speakers(55)), 2);
        assert_eq!(drawn().unwrap(), before);
        // Or are gone.
        found(&mut p, Some(part), 2);
        drawn();
        let mut rest = speakers(0);
        rest[0].programs.truncate(2);
        // Of this device all is known, whatever another one does.
        p.found(Some(rest), &done(2, vec![], true));
        assert_eq!(drawn().unwrap()[2..], before[4..]);

        // Nothing is known of any.
        let (mut p, _rx) = panel();
        let mut none = vec![device(1, "扬声器", true, vec![])];
        none[0].whole = false;
        found(&mut p, Some(none), 0);
        assert_eq!(drawn().unwrap()[2..], ["有应用读取不到，正在重试…"]);
    }
}
