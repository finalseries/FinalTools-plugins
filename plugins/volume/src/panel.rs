//! The panel: a line for the device, one for each program on it, and the devices to choose from when there are several.
//!
//! What the person set shows at once and stays until Windows has done it, so that a look at the volumes from a moment
//! before does not throw the slider back. The programs keep their places while the panel is open, so that nothing moves
//! under the pointer: those playing when it opened first, by name; later ones below.

use std::collections::HashMap;
use std::sync::mpsc::Sender;

use ft_plugin_guest::core::ui::{Event, Kind, ListRow, Node, TextStyle, Tree};
use ft_plugin_guest::Remote;

use crate::mixer::{Change, Device, Done, Order, Program};

/// Programs shown at once; the rest is on the next pages.
pub const MAX_PROGRAMS: usize = 100;
/// Devices listed at once, as above.
const MAX_DEVICES: usize = 100;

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
    /// The page of devices, from 0.
    devices: usize,
    /// The volumes the person set, by id, until Windows has done it.
    asked: HashMap<u32, Asked>,
    /// The devices set with keys, by id.
    keys: HashMap<u32, Keys>,
    /// The slider that the pointer holds.
    dragged: Option<u32>,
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
    /// Where the slider was put.
    value: i32,
}

/// The presses of keys that did not move a device yet.
struct Keys {
    /// Where the device was at the first of them.
    at: i32,
    /// It was seen elsewhere since.
    moved: bool,
    /// How far the last one went.
    by: i32,
    goal: i32,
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
            devices: 0,
            asked: HashMap::new(),
            keys: HashMap::new(),
            dragged: None,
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

    /// What a look at the volumes found, after what was `done`. From then on it is that what is shown.
    pub fn found(&mut self, devices: Option<Vec<Device>>, done: &Done) {
        for (id, taken) in &done.taken {
            let mut programs = self.places.values_mut().flatten();
            if let Some(p) = programs.find(|p| p.id == *id) {
                // The last that is known of it, should it give no answer now.
                p.percent = Some(*taken);
            }
        }
        self.asked.retain(|_, asked| asked.number > done.through);
        let set = done
            .set
            .iter()
            .map(|(id, took)| (What::Percent(*id), *took));
        let muted = done.muted.iter().map(|(id, took)| (What::Mute(*id), *took));
        for (what, took) in set.chain(muted) {
            // The person tried again meanwhile, and that is still to come.
            let old = self.wished.get(&what).is_some_and(|n| *n > done.through);
            if !took && !old {
                self.failed = Some(what);
                if let What::Percent(id) = what {
                    self.keys.remove(&id);
                }
            } else if took && self.failed == Some(what) {
                self.failed = None;
            }
        }
        self.missing = done.missing;
        let there = devices.iter().flatten();
        // Moved, by the keys or by another, they begin anew, also when it comes back to where it was. But not before all that
        // was asked is done: the next press goes on from the last one, not from what an earlier one did.
        let asked = &self.asked;
        self.keys.retain(|id, keys| {
            let now = there.clone().find(|d| d.id == *id);
            keys.moved |= now.is_none_or(|d| d.percent != keys.at);
            !keys.moved || asked.contains_key(id)
        });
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
            Event::Slid { id, value, done } => {
                if let Some(id) = number(&id, "volume.") {
                    let percent = self.goal(id, value, done);
                    let number = self.ask(id, Change::Percent(percent));
                    self.asked.insert(id, Asked { number, value });
                }
            }
            Event::Clicked { id } if id == "page.next" => self.page += 1,
            Event::Clicked { id } if id == "page.back" => {
                self.page = self.page.saturating_sub(1);
            }
            Event::Clicked { id } if id == "devices.next" => self.devices += 1,
            Event::Clicked { id } if id == "devices.back" => {
                self.devices = self.devices.saturating_sub(1);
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

    /// What to ask Windows for when the slider was put on `value`. That is `value`, but for a device that several presses of
    /// a key did not move, since its next step is farther: then it is as far as they go together.
    fn goal(&mut self, id: u32, value: i32, done: bool) -> i32 {
        let dragged = std::mem::replace(&mut self.dragged, (!done).then_some(id)) == Some(id);
        let pending = self.asked.get(&id).map(|a| a.value);
        let before = self.keys.remove(&id);
        let Some(at) = self.device(id).map(|d| d.percent) else {
            return value;
        };
        let by = value - pending.unwrap_or(at);
        // Dragged, it is where the pointer is. Else it is a key, or several that came as one while the plug-in was busy. A
        // short drag that came as one looks the same, and ends less than a step of the device beside the pointer.
        if !done || dragged || by == 0 {
            return value;
        }
        let keys = match before.filter(|keys| keys.by.signum() == by.signum()) {
            Some(keys) => Keys {
                by,
                goal: (keys.goal + by).clamp(0, 100),
                ..keys
            },
            None => Keys {
                at,
                moved: false,
                by,
                goal: value,
            },
        };
        let goal = keys.goal;
        self.keys.insert(id, keys);
        goal
    }

    fn device(&self, id: u32) -> Option<&Device> {
        match &self.found {
            Found::Devices(devices) => devices.iter().find(|d| d.id == id),
            _ => None,
        }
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
        programs
            .map(|p| p.name.as_str())
            .or_else(|| self.device(id).map(|d| d.name.as_str()))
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
                            Some(device.percent),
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
                    let pages = devices.len().div_ceil(MAX_DEVICES);
                    self.devices = self.devices.min(pages - 1);
                    let rows = devices
                        .iter()
                        .skip(self.devices * MAX_DEVICES)
                        .take(MAX_DEVICES)
                        .map(|d| row(d, shown.is_some_and(|s| s.id == d.id)));
                    lines.push(node(
                        "devices",
                        Kind::List {
                            rows: rows.collect(),
                        },
                    ));
                    if pages > 1 {
                        let of = format!("共 {} 个播放设备", devices.len());
                        lines.push(turner("devices", self.devices, pages, &of));
                    }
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
    if fitting.is_empty() && !whole {
        lines.push(hint("none", "有应用读取不到，正在重试…"));
    } else if places.is_empty() {
        lines.push(hint("none", "没有应用在这个设备上播放声音"));
    } else if fitting.is_empty() {
        lines.push(hint("none", "没有匹配的应用"));
    } else if pages > 1 {
        let of = format!("共 {} 个应用", fitting.len());
        lines.push(turner("page", *page, pages, &of));
    }
}

/// Says which page is shown, and turns it with `<name>.back` and `<name>.next`.
fn turner(name: &str, page: usize, pages: usize, of: &str) -> Node {
    let button = |to: &str, label: &str, enabled| {
        let label = label.into();
        node(&format!("{name}.{to}"), Kind::Button { label, enabled })
    };
    let at = format!("第 {} / {pages} 页，{of}", page + 1);
    let children = vec![
        hint(&format!("{name}.at"), &at),
        button("back", "上一页", page > 0),
        button("next", "下一页", page + 1 < pages),
    ];
    node(&format!("{name}.turn"), Kind::Row { children })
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

/// `percent` is None for what never gave an answer. `muted` is for what gives none now: nothing can be done to it until it
/// does.
fn line(
    asked: &HashMap<u32, Asked>,
    id: u32,
    name: &str,
    percent: Option<i32>,
    muted: Option<bool>,
) -> Node {
    let style = TextStyle::Body;
    let value = asked.get(&id).map(|a| a.value).or(percent);
    let slider = Kind::Slider {
        value: value.unwrap_or(0),
        min: 0,
        max: 100,
        step: 1,
        shown: value.is_some(),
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
            percent: Some(percent),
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

    fn done(through: u64, set: Vec<(u32, bool)>, missing: bool) -> Done {
        Done {
            through,
            set,
            taken: Vec::new(),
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
                shown,
                ..
            } => {
                let off = if *enabled { "" } else { " off" };
                let number = if *shown {
                    format!("{value}{unit}")
                } else {
                    "?".into()
                };
                format!("{number}{off}")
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
    fn a_device_with_few_steps_is_shown_as_it_is_and_moved_by_the_keys() {
        // Steps of ten, as a device may have.
        let (mut p, rx) = panel();
        let look = |p: &mut Panel, percent: i32, set: Vec<(u32, bool)>| {
            let mut now = speakers(40);
            now[0].percent = percent;
            p.found(Some(now), &done(p.last, set, false));
            drawn().map(|lines| lines[0].clone())
        };
        let line = |percent: i32| Some(format!("扬声器 {percent}% [静音 mute.1]"));
        let asked = || match rx.try_iter().last() {
            Some(Order::Set {
                change: Change::Percent(p),
                ..
            }) => p,
            other => panic!("{other:?}"),
        };
        let slid = |value, done| Event::Slid {
            id: "volume.1".into(),
            value,
            done,
        };
        look(&mut p, 50, vec![]);
        // Each press is one on from what is shown, and what is shown is what is.
        let mut at = 50;
        for goal in 51..=55 {
            p.event(slid(at + 1, true));
            assert_eq!(drawn().unwrap()[0], line(at + 1).unwrap());
            assert_eq!(asked(), goal);
            at = (goal + 5) / 10 * 10;
            assert_eq!(look(&mut p, at, vec![(1, true)]), line(at));
        }
        assert_eq!(at, 60);
        // From there anew, several before Windows did the first, and back again.
        for (value, goal) in [(61, 61), (62, 62), (63, 63)] {
            p.event(slid(value, true));
            assert_eq!(asked(), goal);
        }
        assert_eq!(look(&mut p, 60, vec![(1, true)]), line(60));
        for (value, goal) in [(61, 64), (59, 59)] {
            p.event(slid(value, true));
            assert_eq!(asked(), goal);
            look(&mut p, 60, vec![(1, true)]);
        }
        // Nor after it went elsewhere and came back.
        p.event(slid(61, true));
        assert_eq!(asked(), 61);
        look(&mut p, 70, vec![(1, true)]);
        look(&mut p, 60, vec![]);
        p.event(slid(61, true));
        assert_eq!(asked(), 61);
        look(&mut p, 50, vec![(1, true)]);
        look(&mut p, 60, vec![]);
        // Not when Windows did not take it, not when another changed it, and not by dragging.
        for (now, took) in [(60, false), (30, true)] {
            p.event(slid(61, true));
            asked();
            look(&mut p, now, vec![(1, took)]);
            p.event(slid(now + 1, true));
            assert_eq!(asked(), now + 1);
            look(&mut p, 60, vec![(1, true)]);
        }
        p.event(slid(61, true));
        look(&mut p, 60, vec![(1, true)]);
        for (value, done) in [(61, false), (62, false), (62, true), (100, true)] {
            p.event(slid(value, done));
            assert_eq!(asked(), value);
        }
        // Let go of one or ten from where it is shown, too.
        look(&mut p, 60, vec![(1, true)]);
        for end in [61, 64, 70] {
            p.event(slid(end, false));
            look(&mut p, 60, vec![(1, true)]);
            p.event(slid(end, true));
            look(&mut p, 60, vec![(1, true)]);
            p.event(slid(61, true));
            assert_eq!(asked(), 61);
            look(&mut p, 60, vec![(1, true)]);
            // Home, so that the presses begin anew.
            p.event(slid(0, true));
            look(&mut p, 60, vec![(1, true)]);
        }
    }

    #[test]
    fn a_press_goes_on_from_the_last_though_only_an_earlier_one_was_done() {
        let (mut p, rx) = panel();
        let at = |percent| {
            let mut now = speakers(40);
            now[0].percent = percent;
            Some(now)
        };
        found(&mut p, at(50), 0);
        let press = |p: &mut Panel, value| {
            p.event(Event::Slid {
                id: "volume.1".into(),
                value,
                done: true,
            });
            let Some(Order::Set { change, .. }) = rx.try_iter().last() else {
                panic!()
            };
            change
        };
        for goal in 51..=54 {
            assert_eq!(press(&mut p, 51), Change::Percent(goal));
            let last = p.last;
            found(&mut p, at(50), last);
        }
        // One that Windows did not take, told when the next is on its way already.
        assert_eq!(press(&mut p, 51), Change::Percent(55));
        assert_eq!(press(&mut p, 52), Change::Percent(56));
        let first = p.last - 1;
        p.found(at(50), &done(first, vec![(1, false)], false));
        assert_eq!(press(&mut p, 53), Change::Percent(57));
        // The last one, and the presses begin anew.
        let last = p.last;
        p.found(at(50), &done(last, vec![(1, false)], false));
        for goal in 51..=54 {
            assert_eq!(press(&mut p, 51), Change::Percent(goal));
            let last = p.last;
            found(&mut p, at(50), last);
        }
        // Two that came as one while the plug-in was busy, after one that moves it.
        assert_eq!(press(&mut p, 51), Change::Percent(55));
        assert_eq!(press(&mut p, 53), Change::Percent(57));
        let last = p.last;
        found(&mut p, at(50), last);
        assert_eq!(press(&mut p, 0), Change::Percent(0));
        found(&mut p, at(50), last + 1);
        for goal in 51..=54 {
            assert_eq!(press(&mut p, 51), Change::Percent(goal));
            let last = p.last;
            found(&mut p, at(50), last);
        }
        // Two quick ones, of which the first moves it; then another.
        assert_eq!(press(&mut p, 51), Change::Percent(55));
        assert_eq!(press(&mut p, 52), Change::Percent(56));
        let first = p.last - 1;
        found(&mut p, at(60), first);
        assert_eq!(press(&mut p, 53), Change::Percent(57));
        // All done, it goes on from where it is.
        let last = p.last;
        found(&mut p, at(60), last);
        assert_eq!(press(&mut p, 61), Change::Percent(61));
    }

    #[test]
    fn what_another_program_sets_is_shown() {
        let (mut p, _rx) = panel();
        found(&mut p, Some(speakers(40)), 0);
        p.event(slid(1, 70));
        assert_eq!(drawn().unwrap()[0], "扬声器 70% [静音 mute.1]");
        // Set right after the person did, and seen with that.
        let mut now = speakers(40);
        now[0].percent = 30;
        p.found(Some(now), &done(1, vec![(1, true)], false));
        assert_eq!(drawn().unwrap()[0], "扬声器 30% [静音 mute.1]");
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
        found(&mut p, Some(vec![device(1, "扬声器", true, vec![])]), 2);
        assert_eq!(drawn().unwrap()[2..], ["没有应用在这个设备上播放声音"]);
        found(&mut p, Some(speakers(40)), 2);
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
        p.found(Some(speakers(40)), &done(last + 1, vec![(4, true)], false));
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
    fn every_one_of_many_devices_can_be_chosen() {
        let (mut p, _rx) = panel();
        let many = |n: u32| {
            let devices = (1..=n).map(|id| device(id, &format!("设备{id}。"), id == 1, vec![]));
            Some(devices.collect::<Vec<_>>())
        };
        let count = 10 * MAX_DEVICES as u32 + 1;
        found(&mut p, many(count), 0);
        assert_eq!(
            drawn().unwrap().last().unwrap(),
            "第 1 / 11 页，共 1001 个播放设备 [上一页 devices.back off] [下一页 devices.next]"
        );
        for _ in 0..11 {
            p.event(clicked("devices.next"));
        }
        let last = [
            "设备1001。<>",
            "第 11 / 11 页，共 1001 个播放设备 [上一页 devices.back] [下一页 devices.next off]",
        ];
        assert!(drawn().unwrap().ends_with(&last.map(String::from)));
        p.event(Event::RowClicked {
            list: "devices".into(),
            row: format!("device.{count}"),
        });
        assert_eq!(
            drawn().unwrap()[0],
            format!("设备1001。 60% [静音 mute.{count}]")
        );
        p.event(clicked("devices.back"));
        assert!(drawn().unwrap()[5].starts_with("设备901。<>"));
        // Fewer: it is on a page that is there.
        found(&mut p, many(2), 0);
        assert_eq!(
            drawn().unwrap().last().unwrap(),
            "设备1。<正在显示 · 默认>设备2。<>"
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
        let taken = Done {
            taken: vec![(4, 55)],
            ..done(1, vec![(4, true)], false)
        };
        p.found(Some(part.clone()), &taken);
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
        assert_eq!(drawn().unwrap()[3], now[3]);
        // What one try did stays known though the next, on its way by then, fails.
        p.event(slid(4, 60));
        p.event(slid(4, 95));
        let taken = Done {
            taken: vec![(4, 60)],
            ..done(3, vec![(4, true)], false)
        };
        p.found(Some(part.clone()), &taken);
        found(&mut p, Some(part.clone()), 4);
        assert_eq!(drawn().unwrap()[3], "web 60% off [重试中 wait.4 off]");
        // Both are there again.
        found(&mut p, Some(speakers(55)), 4);
        assert_eq!(drawn().unwrap(), before);
        // Or are gone.
        found(&mut p, Some(part), 4);
        drawn();
        let mut rest = speakers(0);
        rest[0].programs.truncate(2);
        // Of this device all is known, whatever another one does.
        p.found(Some(rest), &done(4, vec![], true));
        assert_eq!(drawn().unwrap()[2..], before[4..]);

        // One that never gave an answer has no number, until it does.
        let (mut p, _rx) = panel();
        let mut new = speakers(40);
        (new[0].programs[2].known, new[0].programs[2].percent) = (false, None);
        found(&mut p, Some(new), 0);
        let web = || {
            let mut lines = drawn().unwrap().into_iter();
            lines.find(|l| l.starts_with("web")).unwrap()
        };
        assert_eq!(web(), "web ? off [重试中 wait.4 off]");
        found(&mut p, Some(speakers(40)), 0);
        assert_eq!(web(), "web 40% [静音 mute.4]");

        // Nothing is known of any.
        let (mut p, _rx) = panel();
        let mut none = vec![device(1, "扬声器", true, vec![])];
        none[0].whole = false;
        found(&mut p, Some(none), 0);
        assert_eq!(drawn().unwrap()[2..], ["有应用读取不到，正在重试…"]);
        // Nor whether there is one of that name.
        let mut some = speakers(40);
        some[0].whole = false;
        found(&mut p, Some(some.clone()), 0);
        p.filter("browser");
        assert_eq!(drawn().unwrap()[2..], ["有应用读取不到，正在重试…"]);
        some[0].whole = true;
        found(&mut p, Some(some), 0);
        assert_eq!(drawn().unwrap()[2..], ["没有匹配的应用"]);
    }
}
