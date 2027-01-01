//! The panel: a line for the device, whose name is where another is chosen when there are several, and one for each program
//! on it. What is typed picks the programs, which are above the device then, and says what Enter does to the first of them:
//! the first slider is always the one that the keys are for.
//!
//! What the person set shows at once and stays until Windows has done it, so that a look at the volumes from a moment
//! before does not throw the slider back. Then it is where Windows has it. Only when a device did not move, since its next
//! step is farther, the slider stays where it was put, and where the device is stands beside its name: so each press of a
//! key goes on from the last one until the device moves.
//!
//! The programs keep their places while the panel is open, so that nothing moves under the pointer: those playing when it
//! opened first, by name; later ones below. What is heard of each is seen on its slider.

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::Arc;

use ft_plugin_guest::core::protocol::PictureId;
use ft_plugin_guest::core::ui::{
    Event, Kind, Node, Picture, RowButton, TextStyle, Tree, MAX_SELECT,
};
use ft_plugin_guest::Remote;
use lang::{tr, trf, Text};

use crate::mixer::{Change, Device, Done, Icon, Order, Program};
use crate::typed::{self, Does, Typed};

/// Programs shown at once; the rest is on the next pages.
pub const MAX_PROGRAMS: usize = 100;
/// How far a key moves a slider: as the volume keys of a keyboard do.
const STEP: i32 = 2;
/// The room for a name before the slider, in half widths of a Chinese character. A longer one would take a second line.
const NAME: usize = 28;

const MUTE: Text = Text::new("静音", "Mute");
const UNMUTE: Text = Text::new("恢复", "Unmute");

pub struct Panel {
    remote: Remote,
    orders: Sender<Order>,
    found: Found,
    /// A device may be there that was not found.
    missing: bool,
    /// What is typed after the keyword, and what is read in it. What is to be done is gone from there once it is done.
    text: String,
    typed: Typed,
    /// Enter was pressed before the first look at the volumes.
    entered: bool,
    /// The device the person chose, by Windows' identifier; the default one until then.
    chosen: Option<String>,
    /// The programs of each device in their places, as they were when last known.
    places: HashMap<u32, Vec<Program>>,
    /// The device that is shown.
    shown: Option<u32>,
    /// The page of programs, from 0.
    page: usize,
    /// The sliders that are where the person put them, by id.
    puts: HashMap<u32, Put>,
    /// What could not be changed, until the person does the next thing.
    failed: Vec<What>,
    /// The last wish for each and its number, until Windows has done it.
    wished: HashMap<What, (u64, Change)>,
    /// The number of the last wish.
    last: u64,
    /// How loud those are that are heard now, by id.
    sounds: HashMap<u32, u8>,
    pictures: Pictures,
    drawn: Option<Tree>,
    closed: bool,
}

/// What of a panel goes on in the one that is opened in its place. What was done already is not in `typed`, so that Enter
/// does not do it again.
#[derive(Default)]
pub struct Stand {
    chosen: Option<String>,
    text: String,
    typed: Typed,
    entered: bool,
    page: usize,
}

/// The pictures asked for in this panel, each once, by the numbers FinalTools gets them with.
struct Pictures {
    remote: Remote,
    /// Those made before.
    kept: HashMap<Icon, Arc<[u8]>>,
    ids: HashMap<Icon, u32>,
    shown: shown_pictures::Pictures,
    ask: Sender<(u32, Icon)>,
}

impl Pictures {
    /// One made before goes out with the tree that shows it. Of any other the place is there from the start, so that
    /// nothing moves when it comes.
    fn of(&mut self, id: u32, icon: &Icon) -> Node {
        let next = self.ids.len() as u32 + 1;
        let picture = *self.ids.entry(icon.clone()).or_insert_with(|| {
            if let Some(png) = self.kept.get(icon) {
                self.shown.put(&self.remote, PictureId(next), png.clone());
            }
            let _ = self.ask.send((next, icon.clone()));
            next
        });
        let picture = PictureId(picture);
        let picture = Picture::Sent { picture };
        node(&format!("icon.{id}"), Kind::Icon { picture })
    }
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

struct Put {
    value: i32,
    /// Where its device stood still, the last time Windows did a wish for it.
    stood: Option<i32>,
}

impl Panel {
    /// `ask` is told each picture that is needed, for [`Panel::picture`]; also one that is `kept`, which may be too old.
    pub fn new(
        remote: Remote,
        orders: Sender<Order>,
        ask: Sender<(u32, Icon)>,
        kept: HashMap<Icon, Arc<[u8]>>,
    ) -> Panel {
        Panel {
            pictures: Pictures {
                remote: remote.clone(),
                kept,
                ids: HashMap::new(),
                shown: Default::default(),
                ask,
            },
            remote,
            orders,
            found: Found::NotYet,
            missing: false,
            text: String::new(),
            typed: Typed::default(),
            entered: false,
            chosen: None,
            places: HashMap::new(),
            shown: None,
            page: 0,
            puts: HashMap::new(),
            failed: Vec::new(),
            wished: HashMap::new(),
            last: 0,
            sounds: HashMap::new(),
            drawn: None,
            closed: false,
        }
    }

    /// Nothing is drawn from here on: the next tree would be the next panel's.
    pub fn close(&mut self) {
        self.closed = true;
    }

    /// Where the person is in it, for the panel in its place. What waits for the first look is done there and not here.
    pub fn stand(&mut self) -> Stand {
        Stand {
            chosen: self.chosen.clone(),
            text: self.text.clone(),
            typed: self.typed.clone(),
            entered: std::mem::take(&mut self.entered),
            page: self.page,
        }
    }

    /// As the panel before this one stood, before this one is drawn.
    pub fn stand_at(&mut self, before: Stand) {
        self.chosen = before.chosen;
        self.text = before.text;
        self.typed = before.typed;
        self.entered = before.entered;
        self.page = before.page;
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// A picture that was asked for. False once the panel is closed: its number would be another's in the next one.
    pub fn picture(&mut self, id: u32, png: &[u8]) -> bool {
        if !self.closed {
            let shown = &mut self.pictures.shown;
            shown.put(&self.remote, PictureId(id), png);
        }
        !self.closed
    }

    /// The number of the last wish.
    pub fn last(&self) -> u64 {
        self.last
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
        let set = done
            .set
            .iter()
            .map(|(id, took)| (What::Percent(*id), *took));
        let muted = done.muted.iter().map(|(id, took)| (What::Mute(*id), *took));
        for (what, took) in set.chain(muted) {
            // The person tried again meanwhile, and that is still to come.
            let old = self
                .wished
                .get(&what)
                .is_some_and(|(n, _)| *n > done.through);
            if took || !old {
                self.failed.retain(|f| *f != what);
            }
            if !took && !old {
                self.failed.push(what);
                if let What::Percent(id) = what {
                    self.puts.remove(&id);
                }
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
        for (id, _) in &done.set {
            if let Some(put) = self.puts.get_mut(id) {
                let stood = done.stood.iter().find(|(of, _)| of == id);
                put.stood = stood.map(|(_, at)| *at);
            }
        }
        let mut puts = std::mem::take(&mut self.puts);
        puts.retain(|id, put| {
            // Moved since then, it is where another put it. One that only gives no answer may still be there.
            let is = self.device(*id).map(|d| d.percent);
            let same = |at: &i32| is.map_or(done.missing, |is| is == *at);
            put.stood = put.stood.filter(same);
            let wish = self.wished.get(&What::Percent(*id));
            if wish.is_some_and(|(number, _)| *number > done.through) {
                return true;
            }
            put.stood.is_some_and(|at| at != put.value)
        });
        self.puts = puts;
        self.wished.retain(|_, (number, _)| *number > done.through);
        if std::mem::take(&mut self.entered) {
            self.enter();
        }
        self.draw();
    }

    /// How loud each is that is heard now, by id and from 0 to 100. The sliders stay where they are.
    pub fn sounds(&mut self, levels: Vec<(u32, u8)>) {
        self.sounds = levels.into_iter().collect();
        if self.closed {
            return;
        }
        let Some(tree) = &mut self.drawn else {
            return self.draw();
        };
        // Everything but the levels, including a pending mute, was settled by the last draw.
        if Self::sound(&mut tree.root, &self.sounds, None) {
            self.pictures.shown.show(&self.remote, tree.clone());
        }
    }

    pub fn typed(&mut self, text: &str) {
        if text != self.text {
            self.text = text.into();
            self.read();
            // Enter was for what was there before.
            self.entered = false;
        }
        self.draw();
    }

    fn read(&mut self) {
        let typed = typed::read(&self.text);
        if typed.name != self.typed.name {
            self.page = 0;
        }
        self.typed = typed;
    }

    /// Does what is typed, to the one it is for.
    fn enter(&mut self) {
        let Some(does) = self.typed.does else { return };
        let target = self.target().filter(|t| !t.has(does));
        let Some(target) = target else { return };
        let id = target.id;
        match does {
            Does::To(_) | Does::By(_) => self.put(id, target.after(does)),
            Does::Muted(muted) => self.ask(id, Change::Muted(muted)),
        }
        self.typed.does = None;
    }

    /// What is typed is for the first of the programs that are shown, on whichever page, or for the device when it names none.
    fn target(&self) -> Option<Target<'_>> {
        let device = showing(&self.found, self.chosen.as_deref(), self.missing)?;
        let (id, name, percent) = if self.typed.name.is_empty() {
            (device.id, &device.name, device.percent)
        } else {
            let places = self.places.get(&device.id)?;
            // One that gives no answer now is still the one that is meant, and not the next.
            let page = Page::of(places, &self.typed.name, self.page);
            let first = page.programs.first().filter(|p| p.known)?;
            (first.id, &first.name, first.percent?)
        };
        let at = self.puts.get(&id).map_or(percent, |put| put.value);
        Some(Target {
            id,
            name,
            at,
            muted: self.is_muted(id),
            program: !self.typed.name.is_empty(),
        })
    }

    pub fn event(&mut self, event: Event) {
        self.failed.clear();
        match event {
            Event::Slid { id, value, .. } => {
                if let Some(id) = number(&id, "volume.") {
                    self.put(id, value);
                }
            }
            Event::Entered { text } => {
                self.text = text;
                self.read();
                self.entered = matches!(self.found, Found::NotYet);
                self.enter();
            }
            Event::Clicked { id } if id.starts_with("enter.") => {
                // The button says for what and to what: it is gone when that is another now, and the press with it.
                let now = self.typed.does.zip(self.target());
                if now.is_some_and(|(does, target)| target.button(does) == id) {
                    self.enter();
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
            Event::Chosen { option, .. } => {
                let device = number(&option, "device.").and_then(|id| self.device(id));
                if let Some(output) = device.map(|d| d.output.clone()) {
                    self.chosen = Some(output);
                }
            }
            _ => {}
        }
        self.draw();
    }

    /// Puts a slider somewhere. Who does that wants to hear it, so what is muted is not any more, but for a slider at 0.
    fn put(&mut self, id: u32, value: i32) {
        let put = Put {
            value,
            stood: self.puts.get(&id).and_then(|before| before.stood),
        };
        self.puts.insert(id, put);
        // The volume comes first: it is not heard as loud as it was.
        self.ask(id, Change::Percent(value));
        if value > 0 && self.is_muted(id) {
            self.ask(id, Change::Muted(false));
        }
    }

    /// As the person wants it, or else as it is known to be.
    fn is_muted(&self, id: u32) -> bool {
        if let Some((_, Change::Muted(muted))) = self.wished.get(&What::Mute(id)) {
            return *muted;
        }
        let mut programs = self.places.values().flatten();
        match programs.find(|p| p.id == id) {
            Some(program) => program.known && program.muted,
            None => self.device(id).is_some_and(|d| d.muted),
        }
    }

    fn device(&self, id: u32) -> Option<&Device> {
        match &self.found {
            Found::Devices(devices) => devices.iter().find(|d| d.id == id),
            _ => None,
        }
    }

    fn ask(&mut self, id: u32, change: Change) {
        self.last += 1;
        let number = self.last;
        let what = match change {
            Change::Percent(_) => What::Percent(id),
            Change::Muted(_) => What::Mute(id),
        };
        self.wished.insert(what, (number, change));
        let _ = self.orders.send(Order::Set { id, change, number });
    }

    pub fn draw(&mut self) {
        if self.closed {
            return;
        }
        let mut tree = self.tree();
        Self::sound(&mut tree.root, &self.sounds, Some(self));
        if self.drawn.as_ref() != Some(&tree) {
            self.pictures.shown.show(&self.remote, tree.clone());
            self.drawn = Some(tree);
        }
    }

    /// Updates every slider and tells whether any level changed. Only a new tree needs to ask which are muted.
    fn sound(node: &mut Node, levels: &HashMap<u32, u8>, panel: Option<&Self>) -> bool {
        match &mut node.kind {
            Kind::Column { children } | Kind::Row { children } => {
                let mut changed = false;
                for child in children {
                    changed |= Self::sound(child, levels, panel);
                }
                changed
            }
            Kind::Slider {
                sounds,
                muted,
                enabled: true,
                ..
            } => {
                let Some(id) = number(&node.id, "volume.") else {
                    return false;
                };
                if let Some(panel) = panel {
                    *muted = panel.is_muted(id);
                }
                let next = (!*muted).then(|| levels.get(&id).copied().unwrap_or(0));
                let changed = *sounds != next;
                *sounds = next;
                changed
            }
            _ => false,
        }
    }

    /// Of what is shown, with its id.
    fn name(&self, what: What) -> Option<(u32, &str)> {
        let (What::Percent(id) | What::Mute(id)) = what;
        let programs = self.places.values().flatten().find(|p| p.id == id);
        programs
            .map(|p| p.name.as_str())
            .or_else(|| self.device(id).map(|d| d.name.as_str()))
            .map(|name| (id, name))
    }

    fn tree(&mut self) -> Tree {
        let mut lines = Vec::new();
        match &self.found {
            Found::NotYet => lines.push(hint(
                "state",
                tr!("正在读取音量…", "Loading volume levels…"),
            )),
            Found::Nothing => lines.push(hint(
                "state",
                tr!(
                    "读取不到 Windows 的音量，正在重试…",
                    "Couldn’t read the volume from Windows. Trying again…"
                ),
            )),
            Found::Devices(devices) => {
                let shown = showing(&self.found, self.chosen.as_deref(), self.missing);
                let several = devices.len() > 1 || (shown.is_none() && !devices.is_empty());
                match shown {
                    None if self.missing => {
                        let text = tr!(
                            "读取不到要显示的播放设备，正在重试…",
                            "Couldn’t read this playback device. Trying again…"
                        );
                        lines.push(hint("state", text));
                    }
                    None if devices.is_empty() => lines.push(hint(
                        "state",
                        tr!("没有可用的播放设备", "No playback devices are available"),
                    )),
                    None => {}
                    Some(device) => {
                        // The first that is shown goes on at the page of the panel before.
                        let before = self.shown.replace(device.id);
                        if before.is_some_and(|id| id != device.id) {
                            self.page = 0;
                        }
                        let apart = apart(&self.puts, device.id, Some(device.percent));
                        let name = if several {
                            choice(devices, Some(device), apart)
                        } else {
                            let name = fitting(&device.name, apart);
                            text(&format!("name.{}", device.id), &name)
                        };
                        let first = line(
                            &self.puts,
                            device.id,
                            [self.pictures.of(device.id, &device.icon), name],
                            Some(device.percent),
                            Some(device.muted),
                        );
                        let under = node("under-device", Kind::Divider);
                        let mut on_it = Vec::new();
                        programs(
                            &mut on_it,
                            self.places.get(&device.id).map_or(&[], Vec::as_slice),
                            device.whole,
                            &self.typed.name,
                            &mut self.page,
                            &self.puts,
                            &mut self.pictures,
                        );
                        if self.typed.name.is_empty() {
                            lines.extend([first, under]);
                            lines.append(&mut on_it);
                        } else {
                            lines.append(&mut on_it);
                            lines.extend([under, first]);
                        }
                    }
                }
                if several && shown.is_none() {
                    lines.push(choice(devices, None, None));
                }
            }
        }
        if let Some((does, target)) = self.typed.does.zip(self.target()) {
            lines.insert(0, enter(does, &target));
        }
        let mut failed: Vec<(u32, &str)> = Vec::new();
        for (id, name) in self.failed.iter().filter_map(|what| self.name(*what)) {
            if failed.iter().all(|(of, _)| *of != id) {
                failed.push((id, name));
            }
        }
        if let Some((_, name)) = failed.first() {
            let text = match failed.len() {
                1 => trf!(
                    "没能更改「{name}」，请再试一次",
                    "Couldn’t change “{name}”. Try again."
                ),
                several => trf!(
                    zh: ("没能更改「{name}」等 {several} 项，请再试一次"),
                    en: ("Couldn’t change “{name}” and {}. Try again.", lang::count(several - 1, "other", "others"))
                ),
            };
            lines.push(hint("failed", &text));
        }
        Tree {
            root: node("all", Kind::Column { children: lines }),
        }
    }
}

/// What something typed is for: `at` is where its slider is.
struct Target<'a> {
    id: u32,
    name: &'a str,
    at: i32,
    muted: bool,
    program: bool,
}

impl Target<'_> {
    /// Where its slider is after that.
    fn after(&self, does: Does) -> i32 {
        match does {
            Does::To(to) => to,
            Does::By(by) => (self.at + by).clamp(0, 100),
            Does::Muted(_) => self.at,
        }
    }

    /// The id of the button that does it.
    fn button(&self, does: Does) -> String {
        let to = match does {
            Does::Muted(true) => "mute".into(),
            Does::Muted(false) => "unmute".into(),
            _ => self.after(does).to_string(),
        };
        format!("enter.{}.{to}", self.id)
    }

    /// Whether it is so already.
    fn has(&self, does: Does) -> bool {
        let silent = self.muted && self.at > 0;
        match does {
            // A program shows the loudest session and is silent only when all are muted.
            // Neither tells us that an exact level or an unmute already holds for every session.
            Does::To(_) | Does::Muted(false) if self.program => false,
            Does::Muted(muted) => self.muted == muted,
            _ => self.after(does) == self.at && !silent,
        }
    }
}

/// The device that is shown: the one the person `chosen`, by Windows' identifier, or else the default one.
fn showing<'a>(found: &'a Found, chosen: Option<&str>, missing: bool) -> Option<&'a Device> {
    let Found::Devices(devices) = found else {
        return None;
    };
    let is_chosen = |d: &&Device| chosen == Some(&d.output);
    // No other takes the place of one that may be there still: its slider would be under the person's hand.
    let may_be_gone = chosen.is_none() || !missing;
    let default = || devices.iter().find(|d| d.default && may_be_gone);
    let only = || devices.first().filter(|_| devices.len() == 1 && !missing);
    let chosen = devices.iter().find(is_chosen);
    chosen.or_else(default).or_else(only)
}

/// The programs that are shown together, of `count` that fit what is typed.
struct Page<'a> {
    programs: Vec<&'a Program>,
    /// Of how many pages it is which one, from 0.
    at: usize,
    pages: usize,
    count: usize,
}

impl<'a> Page<'a> {
    /// Page `at` of those with this `name`, or the last one there is.
    fn of(places: &'a [Program], name: &str, at: usize) -> Page<'a> {
        let fits = |p: &&Program| typed::plain(&p.name).contains(name);
        let found: Vec<&Program> = places.iter().filter(fits).collect();
        let count = found.len();
        let pages = count.div_ceil(MAX_PROGRAMS).max(1);
        let at = at.min(pages - 1);
        let programs = found.into_iter().skip(at * MAX_PROGRAMS);
        Page {
            programs: programs.take(MAX_PROGRAMS).collect(),
            at,
            pages,
            count,
        }
    }
}

/// What Enter does, with a button that does it too; or that there is nothing to do.
fn enter(does: Does, target: &Target) -> Node {
    let (name, at, to) = (target.name, target.at, target.after(does));
    if target.has(does) {
        let is = match does {
            Does::Muted(true) => trf!("「{name}」已经静音了", "“{name}” is already muted"),
            Does::Muted(false) => trf!("「{name}」已经有声音", "“{name}” isn’t muted"),
            _ => trf!("「{name}」已经是 {to}%", "“{name}” is already at {to}%"),
        };
        return hint("typed", &is);
    }
    let (says, label) = match does {
        Does::Muted(true) => (
            trf!("按 Enter 静音「{name}」", "Press Enter to mute “{name}”"),
            MUTE.into(),
        ),
        Does::Muted(false) => (
            trf!(
                "按 Enter 恢复「{name}」的声音",
                "Press Enter to unmute “{name}”"
            ),
            UNMUTE.into(),
        ),
        _ => (
            trf!(
                "按 Enter 调整「{name}」：{at}% → {to}%",
                "Press Enter to adjust “{name}”: {at}% → {to}%"
            ),
            trf!("设为 {to}%", "Set to {to}%"),
        ),
    };
    let button = Kind::Button {
        label,
        enabled: true,
        strong: true,
    };
    let children = vec![hint("says", &says), node(&target.button(does), button)];
    node("typed", Kind::Row { children })
}

/// The devices to choose from, with the one that is `shown`.
fn choice(devices: &[Device], shown: Option<&Device>, apart: Option<i32>) -> Node {
    let mut offered: Vec<&Device> = devices.iter().take(MAX_SELECT).collect();
    // More than any computer has: the one that is shown is there in any case.
    if let Some(shown) = shown.filter(|s| offered.iter().all(|d| d.id != s.id)) {
        offered.pop();
        offered.push(shown);
    }
    let option = |d: &&Device| {
        let is_shown = shown.is_some_and(|s| s.id == d.id);
        let apart = apart.filter(|_| is_shown);
        let apart = apart.map_or(String::new(), really);
        let default = if d.default {
            tr!(" · 默认", " · Default")
        } else {
            ""
        };
        RowButton {
            id: format!("device.{}", d.id),
            label: format!("{apart}{}{default}", d.name),
        }
    };
    let select = Kind::Select {
        label: String::new(),
        options: offered.iter().map(option).collect(),
        chosen: shown.map_or(String::new(), |s| format!("device.{}", s.id)),
        placeholder: tr!("请选一个播放设备", "Choose a playback device").into(),
        enabled: true,
    };
    node("device", select)
}

/// Gives the programs of `device` their places: the ones that have one keep it until they are gone, which is not known
/// while the device's are not all there. Until then what gives no answer stays as it was, but for one that never gave any.
fn place(places: &mut Vec<Program>, device: &Device) {
    let mut now: HashMap<u32, &Program> = device.programs.iter().map(|p| (p.id, p)).collect();
    places.retain_mut(|p| match now.remove(&p.id) {
        Some(now) if now.known => {
            p.clone_from(now);
            true
        }
        there => {
            p.known = false;
            there.is_some() || !device.whole && p.percent.is_some()
        }
    });
    let mut new: Vec<Program> = now.into_values().cloned().collect();
    new.sort_by_cached_key(|p| (p.system, !p.playing, p.name.to_lowercase(), p.id));
    places.extend(new);
}

fn programs(
    lines: &mut Vec<Node>,
    places: &[Program],
    whole: bool,
    filter: &str,
    page: &mut usize,
    puts: &HashMap<u32, Put>,
    pictures: &mut Pictures,
) {
    let shown = Page::of(places, filter, *page);
    *page = shown.at;
    for p in &shown.programs {
        let muted = p.known.then_some(p.muted);
        let name = fitting(&p.name, apart(puts, p.id, p.percent));
        let name = text(&format!("name.{}", p.id), &name);
        let head = [pictures.of(p.id, &p.icon), name];
        lines.push(line(puts, p.id, head, p.percent, muted));
    }
    if shown.count == 0 && !whole {
        lines.push(hint(
            "none",
            tr!(
                "有应用读取不到，正在重试…",
                "Couldn’t read some apps. Trying again…"
            ),
        ));
    } else if places.is_empty() {
        lines.push(hint(
            "none",
            tr!(
                "没有应用在这个设备上播放声音",
                "No apps are playing sound on this device"
            ),
        ));
    } else if shown.count == 0 {
        lines.push(hint("none", tr!("没有匹配的应用", "No matching apps")));
    } else if shown.pages > 1 {
        let of = trf!(zh: ("共 {} 个应用", shown.count), en: ("{}", lang::count(shown.count, "app", "apps")));
        lines.push(turner(shown.at, shown.pages, &of));
    }
}

/// Says which page is shown, and turns it.
fn turner(page: usize, pages: usize, of: &str) -> Node {
    let button = |to: &str, label: &str, enabled| {
        let label = label.into();
        node(
            &format!("page.{to}"),
            Kind::Button {
                label,
                enabled,
                strong: false,
            },
        )
    };
    let at = trf!(
        "第 {} / {pages} 页，{of}",
        "Page {} of {pages}, {of}",
        page + 1
    );
    let children = vec![
        hint("page.at", &at),
        button("back", tr!("上一页", "Previous"), page > 0),
        button("next", tr!("下一页", "Next"), page + 1 < pages),
    ];
    node("page.turn", Kind::Row { children })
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
    let (text, style) = (text.into(), TextStyle::Hint);
    node(id, Kind::Text { text, style })
}

fn text(id: &str, text: &str) -> Node {
    let (text, style) = (text.into(), TextStyle::Body);
    node(id, Kind::Text { text, style })
}

/// Where Windows has it, when its slider is elsewhere and stays there.
fn apart(puts: &HashMap<u32, Put>, id: u32, percent: Option<i32>) -> Option<i32> {
    let put = puts.get(&id)?;
    // Not before it was done: then it is only a moment behind.
    percent.filter(|is| put.stood.is_some() && put.value != *is)
}

/// What stands before a name whose volume is not where its slider is.
fn really(is: i32) -> String {
    trf!("实际 {is}% · ", "Actual {is}% · ")
}

/// A name with where it is `apart` before it, in one line: of a long one the end is left out.
fn fitting(name: &str, apart: Option<i32>) -> String {
    let wide = |c: char| if c < '\u{1100}' { 1 } else { 2 };
    let width = |s: &str| s.chars().map(wide).sum::<usize>();
    let before = apart.map_or(String::new(), really);
    let room = NAME.saturating_sub(width(&before));
    if width(name) <= room {
        return format!("{before}{name}");
    }
    let mut left = room - 1;
    let within = |c: &char| {
        let fits = wide(*c) <= left;
        left = left.saturating_sub(wide(*c));
        fits
    };
    let cut: String = name.chars().take_while(within).collect();
    format!("{before}{}…", cut.trim_end())
}

/// `percent` is None for what never gave an answer. `muted` is for what gives none now: nothing can be done to it until it
/// does.
fn line(
    puts: &HashMap<u32, Put>,
    id: u32,
    head: [Node; 2],
    percent: Option<i32>,
    muted: Option<bool>,
) -> Node {
    let value = puts.get(&id).map(|p| p.value).or(percent);
    let slider = Kind::Slider {
        value: value.unwrap_or(0),
        min: 0,
        max: 100,
        step: STEP,
        shown: value.is_some(),
        unit: "%".into(),
        enabled: muted.is_some(),
        sounds: (muted == Some(false)).then_some(0),
        muted: muted == Some(true),
    };
    // The button's id says what it does, so that a press made just as the sound was muted elsewhere is not turned into the
    // opposite: that button is gone, and the press with it. It is filled for what is muted, which is seen at a glance.
    let (does, label) = match muted {
        Some(true) => ("unmute", UNMUTE.s()),
        Some(false) => ("mute", MUTE.s()),
        None => ("wait", tr!("稍候", "Wait")),
    };
    let button = Kind::Button {
        label: label.into(),
        enabled: muted.is_some(),
        strong: muted == Some(true),
    };
    let mut children = Vec::from(head);
    children.push(node(&format!("volume.{id}"), slider));
    children.push(node(&format!("{does}.{id}"), button));
    node(&format!("line.{id}"), Kind::Row { children })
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
            icon: Icon::Shell(name.into()),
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
            output: name.into(),
            name: name.into(),
            icon: Icon::device(None),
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
        (
            Panel::new(Host::default().remote(), tx, channel().0, HashMap::new()),
            rx,
        )
    }

    fn found(p: &mut Panel, devices: Option<Vec<Device>>, through: u64) {
        p.found(devices, &done(through, vec![], false));
    }

    fn done(through: u64, set: Vec<(u32, bool)>, missing: bool) -> Done {
        Done {
            through,
            set,
            taken: Vec::new(),
            stood: Vec::new(),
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
            Kind::Row { children } => {
                let icon = |n: &&Node| matches!(n.kind, Kind::Icon { .. });
                let others = children.iter().filter(|n| !icon(n)).map(said);
                others.collect::<Vec<_>>().join(" ")
            }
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
            Kind::Button {
                label,
                enabled,
                strong,
            } => {
                let off = if *enabled { "" } else { " off" };
                let strong = if *strong { "!" } else { "" };
                format!("[{label}{strong} {}{off}]", node.id)
            }
            Kind::Divider => "---".into(),
            Kind::Select {
                options, chosen, ..
            } => {
                let shown = |o: &RowButton| if o.id == *chosen { "*" } else { "" };
                let options = options.iter().map(|o| format!("{}{}", shown(o), o.label));
                format!("<{}>", options.collect::<Vec<_>>().join("|"))
            }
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

    fn choose(id: u32) -> Event {
        Event::Chosen {
            id: "device".into(),
            option: format!("device.{id}"),
        }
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
            "Notes 50% [恢复! unmute.3]",
            "A 10% [静音 mute.6]",
        ];
        assert_eq!(drawn().unwrap()[2..], names);
        // One that only gave no answer comes back to its place, one that was gone comes last.
        let mut two = speakers(40);
        two[0].programs = vec![program(3, "Notes", 50, true), program(6, "A", 10, true)];
        let mut three = two.clone();
        three[0].programs.push(program(5, "Music", 80, true));
        let names = |p: &Panel| p.places[&1].iter().map(|p| p.id).collect::<Vec<_>>();
        // Of those that come and go and never gave an answer only the ones that are there are kept.
        for id in [20, 21] {
            let mut part = two.clone();
            part[0].whole = false;
            let mut new = program(id, "New", 0, true);
            (new.percent, new.known) = (None, false);
            part[0].programs.push(new);
            found(&mut p, Some(part), 0);
            assert_eq!(names(&p), [5, 3, 6, id]);
        }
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
        // Then it is what Windows says: here it was not muted after all, and its slider is no longer drawn so.
        found(&mut p, Some(speakers(70)), 3);
        assert_eq!(web(&drawn().unwrap()), "web 70% [静音 mute.4]");
        found(&mut p, Some(speakers(69)), 3);
        assert_eq!(web(&drawn().unwrap()), "web 69% [静音 mute.4]");
    }

    /// The slider of one with the number `id` is put on `value`. What the number of the wish is, and the first line then.
    fn put(p: &mut Panel, rx: &Receiver<Order>, id: u32, value: i32) -> (u64, String) {
        let number = p.last + 1;
        p.event(Event::Slid {
            id: format!("volume.{id}"),
            value,
            done: true,
        });
        assert_eq!(p.last, number);
        let change = Change::Percent(value);
        // Just that is asked for, whether it was a key or the pointer.
        let asked = Order::Set { id, change, number };
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [asked]);
        (number, drawn().unwrap()[0].clone())
    }

    /// The first line once the device is at `is` and the wishes are done `through` there; `stood` when the last of them did
    /// not move it.
    fn look(p: &mut Panel, is: i32, through: u64, stood: bool) -> Option<String> {
        let mut now = speakers(40);
        now[0].percent = is;
        let done = Done {
            stood: stood.then_some((1, is)).into_iter().collect(),
            ..done(through, vec![(1, true)], false)
        };
        p.found(Some(now), &done);
        drawn().map(|lines| lines[0].clone())
    }

    #[test]
    fn a_device_with_few_steps_is_moved_by_the_keys() {
        // Each press is done before the next, or only when so many more were made.
        for (step, behind) in [(10, 0), (25, 0), (100, 0), (10, 1), (100, 1), (100, 30)] {
            let (mut p, rx) = panel();
            look(&mut p, 0, 0, false);
            let (mut at, mut is) = (0, 0);
            let mut waiting = Vec::new();
            loop {
                at += 1;
                let (number, last) = put(&mut p, &rx, 1, at);
                waiting.push((number, at));
                if waiting.len() <= behind {
                    continue;
                }
                let (n, value) = waiting.remove(0);
                let before = std::mem::replace(&mut is, (value + step / 2) / step * step);
                let shown = look(&mut p, is, n, is == before).unwrap_or(last);
                if is != before {
                    let value = if waiting.is_empty() { is } else { at };
                    assert_eq!(shown, format!("扬声器 {value}% [静音 mute.1]"));
                    break;
                }
                let line = format!("实际 {is}% · 扬声器 {at}% [静音 mute.1]");
                assert_eq!(shown, line);
            }
        }
    }

    #[test]
    fn a_slider_goes_where_its_device_went() {
        let (mut p, rx) = panel();
        let line = |value: i32| Some(format!("扬声器 {value}% [静音 mute.1]"));
        let apart =
            |value: i32, is: i32| Some(format!("实际 {is}% · 扬声器 {value}% [静音 mute.1]"));
        look(&mut p, 60, 0, false);
        // Two before the first was done. That it stood still is said from then on, so that nothing flickers.
        let (first, _) = put(&mut p, &rx, 1, 61);
        let (n, shown) = put(&mut p, &rx, 1, 62);
        assert_eq!(Some(shown), line(62));
        assert_eq!(look(&mut p, 60, first, true), apart(62, 60));
        assert_eq!(look(&mut p, 60, n, true), None);
        let (n, shown) = put(&mut p, &rx, 1, 63);
        assert_eq!(Some(shown), apart(63, 60));
        assert_eq!(look(&mut p, 60, n, true), None);
        // The first of two moves it, and the other does not, told one by one or together.
        for together in [false, true] {
            look(&mut p, 60, n, false);
            let (first, _) = put(&mut p, &rx, 1, 70);
            let (n, _) = put(&mut p, &rx, 1, 71);
            if !together {
                assert_eq!(look(&mut p, 70, first, false), None);
            }
            assert_eq!(look(&mut p, 70, n, true), apart(71, 70));
        }
        // Moved elsewhere it is there, also when it comes back.
        let n = p.last;
        found(&mut p, Some(speakers(40)), n);
        assert_eq!(drawn().unwrap()[0], line(60).unwrap());
        // It moved, and another put it elsewhere or back before it was looked at.
        for (value, is) in [(61, 58), (100, 60), (61, 60)] {
            let (n, _) = put(&mut p, &rx, 1, value);
            assert_eq!(look(&mut p, is, n, false), line(is));
        }
        // It stood still, and another moved it since.
        let (n, _) = put(&mut p, &rx, 1, 61);
        let mut now = speakers(40);
        now[0].percent = 30;
        let stood = Done {
            stood: vec![(1, 60)],
            ..done(n, vec![(1, true)], false)
        };
        p.found(Some(now), &stood);
        assert_eq!(drawn().unwrap()[0], line(30).unwrap());
        // Not taken, and with the person going on meanwhile.
        look(&mut p, 60, n, false);
        let (n, _) = put(&mut p, &rx, 1, 61);
        p.found(Some(speakers(40)), &done(n, vec![(1, false)], false));
        assert_eq!(drawn().unwrap()[0], line(60).unwrap());
        let (first, _) = put(&mut p, &rx, 1, 61);
        let (n, _) = put(&mut p, &rx, 1, 62);
        p.found(Some(speakers(40)), &done(first, vec![(1, false)], false));
        assert_eq!(drawn(), None);
        assert_eq!(look(&mut p, 60, n, true), apart(62, 60));
        // It, or Windows, gives no answer for a while. It is where it was after that, or it is not.
        for (is, then) in [(60, apart(62, 60)), (59, line(59))] {
            for devices in [Some(vec![]), None] {
                p.found(devices, &done(n, vec![], true));
                assert!(drawn().is_some());
            }
            let mut now = speakers(40);
            now[0].percent = is;
            found(&mut p, Some(now), n);
            assert_eq!(drawn().map(|lines| lines[0].clone()), then);
        }
        look(&mut p, 60, n, false);
        let (n, _) = put(&mut p, &rx, 1, 62);
        look(&mut p, 60, n, true);
        // Gone, and back.
        found(&mut p, Some(vec![]), n);
        assert_eq!(look(&mut p, 60, n, false), line(60));
        // A program takes each volume: what else is found is another's.
        for is in [45, 40] {
            let (n, _) = put(&mut p, &rx, 4, 50);
            found(&mut p, Some(speakers(is)), n);
            assert_eq!(drawn().unwrap()[3], format!("web {is}% [静音 mute.4]"));
        }
        assert!(p.puts.is_empty() && p.wished.is_empty());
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
            p.event(super::tests::choose(id));
            drawn().unwrap()[2..].to_vec()
        };
        found(&mut p, two(true), 0);
        let first = drawn().unwrap()[2..4].to_vec();
        assert_eq!(first, ["web 1% [静音 mute.4]", "Music 2% [静音 mute.5]"]);
        assert_eq!(choose(&mut p, 7)[0], "web 3% [静音 mute.8]");
        // Now the other one plays.
        found(&mut p, two(false), 0);
        assert_eq!(
            choose(&mut p, 1),
            ["web 1% [静音 mute.4]", "Music 2% [静音 mute.5]"]
        );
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
        assert_eq!(drawn().unwrap(), before, "its slider is grey at once");
        p.found(Some(speakers(40)), &muted(4, false, last));
        // All that is new is the device's own slider, whose try is over: it is not muted.
        assert_eq!(drawn().unwrap(), before);
        p.found(Some(speakers(40)), &muted(4, false, last + 1));
        assert_eq!(drawn().unwrap().len(), 7);
        // Another kind of change says nothing of it.
        p.found(Some(speakers(40)), &done(last + 1, vec![(4, true)], false));
        assert_eq!(drawn(), None);
        p.found(Some(speakers(40)), &muted(4, true, last + 1));
        assert_eq!(drawn().unwrap(), before);
        // Of one that is gone there is nothing to say, and it does not hide the others.
        p.found(Some(speakers(40)), &failed(77));
        assert_eq!(drawn(), None);
        let several = |through| Done {
            muted: vec![(4, false), (3, false), (77, false)],
            ..done(through, vec![(4, false)], false)
        };
        let last = last + 1;
        p.found(Some(speakers(40)), &several(last));
        let said = |lines: Option<Vec<String>>| lines.unwrap().last().unwrap().clone();
        assert_eq!(said(drawn()), "没能更改「web」等 2 项，请再试一次");
        // One of them done is no longer said, the other is.
        p.found(Some(speakers(40)), &muted(3, true, last));
        assert_eq!(said(drawn()), "没能更改「web」，请再试一次");
        p.event(clicked("mute.4"));
        assert_eq!(drawn().unwrap(), before);
    }

    #[test]
    fn what_is_typed_picks_the_programs() {
        let (mut p, _rx) = panel();
        p.typed(" WEB ");
        found(&mut p, Some(speakers(40)), 0);
        assert_eq!(drawn().unwrap()[..2], ["web 40% [静音 mute.4]", "---"]);
        p.typed("nothing");
        assert_eq!(
            drawn().unwrap(),
            ["没有匹配的应用", "---", "扬声器 60% [静音 mute.1]"]
        );
        p.typed("");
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
        p.typed("应用");
        assert_eq!(drawn().unwrap()[0], "未知应用 1% [静音 mute.10]");
    }

    /// Another language has another panel opened in the place of this one.
    #[test]
    fn a_panel_in_the_place_of_another_goes_on_where_that_was() {
        let many = || {
            let programs = (10..10 + 2 * MAX_PROGRAMS as u32).map(|id| program(id, "abc", 1, true));
            Some(vec![device(1, "扬声器", true, programs.collect())])
        };
        let (mut before, _rx) = panel();
        found(&mut before, many(), 0);
        before.event(clicked("page.next"));
        before.event(Event::Entered { text: "+10".into() });
        before.close();
        let (mut next, orders) = panel();
        next.stand_at(before.stand());
        found(&mut next, many(), 0);
        let shown = drawn().unwrap().join("\n");
        assert!(shown.contains("第 2 / 2 页"), "{shown}");
        assert!(!shown.contains("enter."), "done already: {shown}");
        assert!(orders.try_recv().is_err());
        // Enter before the first look is still to come, once, even if the look comes between.
        let (mut before, other) = panel();
        before.event(Event::Entered { text: "30".into() });
        let (mut next, orders) = panel();
        next.stand_at(before.stand());
        found(&mut before, many(), 0);
        before.close();
        assert!(other.try_recv().is_err());
        found(&mut next, many(), 0);
        let change = Change::Percent(30);
        let set = Order::Set {
            id: 1,
            change,
            number: 1,
        };
        assert_eq!(orders.try_recv(), Ok(set));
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
        let first = |lines: Option<Vec<String>>| lines.unwrap()[0].clone();
        found(&mut p, Some(two(1)), 0);
        assert_eq!(first(drawn()), "<*扬声器 · 默认|耳机> 60% [静音 mute.1]");
        // The default one is followed until the person chooses.
        found(&mut p, Some(two(7)), 0);
        assert_eq!(first(drawn()), "<扬声器|*耳机 · 默认> 60% [静音 mute.7]");
        p.event(choose(1));
        let speaker = "<*扬声器|耳机 · 默认> 60% [静音 mute.1]";
        assert_eq!(first(drawn()), speaker);
        found(&mut p, Some(two(7)), 0);
        assert_eq!(drawn(), None);
        // Of several with no default one none is picked for the person.
        let (mut q, _rx) = panel();
        found(&mut q, Some(two(0)), 0);
        assert_eq!(drawn().unwrap(), ["<扬声器|耳机>"]);
        q.event(choose(7));
        assert_eq!(first(drawn()), "<扬声器|*耳机> 60% [静音 mute.7]");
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
        // The chosen one is plugged in again, and has another number.
        let mut again = two(7);
        again[0].id = 9;
        found(&mut p, Some(again), 0);
        assert_eq!(first(drawn()), speaker.replace("mute.1", "mute.9"));
        // A choice of one that is gone changes nothing.
        p.event(choose(1));
        assert_eq!(drawn(), None);
    }

    #[test]
    fn of_too_many_devices_the_one_that_is_shown_is_there() {
        let (mut p, _rx) = panel();
        let count = MAX_SELECT as u32 + 1;
        let many = (1..=count).map(|id| device(id, &format!("设备{id}"), id == count, vec![]));
        found(&mut p, Some(many.collect()), 0);
        let shown = drawn().unwrap()[0].clone();
        assert_eq!(shown.matches('|').count(), MAX_SELECT - 1);
        assert!(shown.contains(&format!("|*设备{count} · 默认>")), "{shown}");
    }

    #[test]
    fn an_exact_request_goes_to_all_sessions_even_when_the_summary_matches() {
        let (mut p, rx) = panel();
        let set = |id, change, number| Order::Set { id, change, number };
        found(&mut p, Some(speakers(80)), 0);
        for text in ["web 80", "web 恢复"] {
            p.event(Event::Entered { text: text.into() });
        }
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            [
                set(4, Change::Percent(80), 1),
                set(4, Change::Muted(false), 2)
            ]
        );
    }

    #[test]
    fn what_is_typed_is_done_on_enter() {
        let entered = |text: &str| Event::Entered { text: text.into() };
        let mut now = speakers(40);
        now[0].programs[3].muted = true;
        let set = |id, change, number| Order::Set { id, change, number };
        // Enter opened the panel, before anything is known.
        let (mut p, rx) = panel();
        p.typed("web 30");
        p.event(entered("web 30"));
        assert_eq!(rx.try_iter().count(), 0);
        found(&mut p, Some(now.clone()), 0);
        let asked: Vec<Order> = rx.try_iter().collect();
        assert_eq!(asked, [set(4, Change::Percent(30), 1)]);
        // The first slider is the one the keys are for then.
        let shown = drawn().unwrap();
        assert_eq!(shown[0], "web 30% [静音 mute.4]");
        assert_eq!(shown[2], "扬声器 60% [静音 mute.1]");
        // It goes on from there, once for each Enter.
        for (number, to) in [(2, 35), (3, 40)] {
            p.typed("web +5");
            p.event(entered("web +5"));
            let asked: Vec<Order> = rx.try_iter().collect();
            assert_eq!(asked, [set(4, Change::Percent(to), number)]);
        }
        // Not again when the volumes are looked at.
        found(&mut p, Some(now.clone()), 3);
        assert_eq!(rx.try_iter().count(), 0);

        // It is said first, and nothing is done until then.
        let says = |p: &mut Panel, text: &str| {
            p.typed(text);
            drawn().unwrap()[0].clone()
        };
        for (text, line) in [
            (
                "80",
                "按 Enter 调整「扬声器」：60% → 80% [设为 80%! enter.1.80]",
            ),
            (
                "-100",
                "按 Enter 调整「扬声器」：60% → 0% [设为 0%! enter.1.0]",
            ),
            ("静音", "按 Enter 静音「扬声器」 [静音! enter.1.mute]"),
            ("恢复", "「扬声器」已经有声音"),
            ("60", "「扬声器」已经是 60%"),
            (
                "mus 恢复",
                "按 Enter 恢复「Music」的声音 [恢复! enter.5.unmute]",
            ),
            // It is muted, and is to be heard.
            (
                "mus 80",
                "按 Enter 调整「Music」：80% → 80% [设为 80%! enter.5.80]",
            ),
            ("nothing 80", "没有匹配的应用"),
        ] {
            assert_eq!(says(&mut p, text), line, "{text}");
        }
        p.event(entered("nothing 80"));
        assert_eq!(rx.try_iter().count(), 0);
        // Its button does the same.
        says(&mut p, "mute");
        p.event(clicked("enter.1.mute"));
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            [set(1, Change::Muted(true), 4)]
        );
        assert_eq!(drawn().unwrap()[0], "扬声器 60% [静音 mute.1]");
        p.event(clicked("enter.1.mute"));
        assert_eq!(rx.try_iter().count(), 0);

        // It gives no answer, and no other is meant.
        now[0].programs[2].known = false;
        now[0].programs.push(program(9, "web too", 40, false));
        found(&mut p, Some(now), 4);
        drawn();
        assert_eq!(says(&mut p, "web 5"), "web 40% off [稍候 wait.4 off]");
    }

    #[test]
    fn only_what_the_person_saw_and_confirmed_is_done() {
        let entered = |text: &str| Event::Entered { text: text.into() };
        let set = |id, change, number| Order::Set { id, change, number };
        let asked = |rx: &Receiver<Order>| rx.try_iter().collect::<Vec<_>>();
        // Enter, and then something else typed before anything is known.
        let (mut p, rx) = panel();
        p.event(entered("web 30"));
        p.typed("100");
        found(&mut p, Some(speakers(40)), 0);
        assert_eq!(asked(&rx), []);

        // The program is gone, or its volume another, when the press comes.
        let mut now = speakers(40);
        now[0].programs.push(program(9, "web too", 40, false));
        found(&mut p, Some(now.clone()), 0);
        p.typed("web +10");
        now[0].programs[2].percent = Some(60);
        found(&mut p, Some(now.clone()), 0);
        p.event(clicked("enter.4.50"));
        now[0].programs.remove(2);
        found(&mut p, Some(now), 0);
        p.event(clicked("enter.4.70"));
        assert_eq!(asked(&rx), []);
        p.event(clicked("enter.9.50"));
        assert_eq!(asked(&rx), [set(9, Change::Percent(50), 1)]);

        // Where it is said to be so already nothing is done.
        let (mut p, rx) = panel();
        found(&mut p, Some(speakers(100)), 0);
        p.event(entered("web +10"));
        assert_eq!(drawn().unwrap()[0], "「web」已经是 100%");
        assert_eq!(asked(&rx), []);
        // But not by how it was before a wish that is on its way.
        p.event(entered("web 静音"));
        p.event(entered("web 恢复"));
        let muted = |to, number| set(4, Change::Muted(to), number);
        assert_eq!(asked(&rx), [muted(true, 1), muted(false, 2)]);
    }

    #[test]
    fn all_of_it_is_in_english_too() {
        lang::with(lang::Lang::En, || {
            let all = |text: &str, count: u32| {
                let (mut p, _rx) = panel();
                p.draw();
                assert_eq!(drawn().unwrap(), ["Loading volume levels…"]);
                let programs = (10..10 + count).map(|id| program(id, "App", 50, true));
                let mut devices = vec![device(1, "Speakers", true, programs.collect())];
                devices.push(device(7, "Headphones", false, vec![]));
                found(&mut p, Some(devices), 0);
                p.typed(text);
                let shown = drawn().unwrap();
                assert!(!lang::has_chinese(&shown.join("\n")), "{shown:?}");
                shown
            };
            assert_eq!(
                all("", 1)[0],
                "<*Speakers · Default|Headphones> 60% [Mute mute.1]"
            );
            assert_eq!(all("", 0)[2], "No apps are playing sound on this device");
            assert_eq!(
                all("", 201)[102],
                "Page 1 of 3, 201 apps [Previous page.back off] [Next page.next]"
            );
            assert_eq!(
                all("80", 1)[0],
                "Press Enter to adjust “Speakers”: 60% → 80% [Set to 80%! enter.1.80]"
            );
            assert_eq!(all("unmute", 1)[0], "“Speakers” isn’t muted");
            assert_eq!(all("nothing 80", 1)[0], "No matching apps");
        });
    }

    #[test]
    fn what_is_typed_is_for_the_page_that_is_shown() {
        let (mut p, rx) = panel();
        let count = MAX_PROGRAMS as u32 + 1;
        let programs = (10..10 + count).map(|id| program(id, "ＡＢＣ—1", 1, true));
        let many = vec![device(1, "扬声器", true, programs.collect())];
        found(&mut p, Some(many), 0);
        // However wide it is written.
        for name in ["abc-1", "ＡＢＣ—1"] {
            p.typed("");
            p.typed(name);
            assert!(drawn().unwrap()[0].starts_with("ＡＢＣ—1 1%"), "{name}");
        }
        p.event(clicked("page.next"));
        let last = 10 + MAX_PROGRAMS as u32;
        p.typed("abc-1 30");
        let shown = drawn().unwrap();
        assert!(shown[0].ends_with(&format!("enter.{last}.30]")));
        assert!(shown[1].ends_with(&format!("mute.{last}]")));
        p.event(Event::Entered {
            text: "abc-1 30".into(),
        });
        let change = Change::Percent(30);
        let set = Order::Set {
            id: last,
            change,
            number: 1,
        };
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [set]);
    }

    #[test]
    fn a_slider_that_is_moved_is_heard() {
        let (mut p, rx) = panel();
        let mut now = speakers(40);
        (now[0].muted, now[0].programs[2].muted) = (true, true);
        found(&mut p, Some(now.clone()), 0);
        for id in [1, 4] {
            p.event(slid(id, 0));
            p.event(slid(id, 10));
            p.event(slid(id, 12));
        }
        let changes = |rx: &Receiver<Order>| {
            let change = |o| match o {
                Order::Set { id, change, .. } => (id, change),
                other => panic!("{other:?}"),
            };
            rx.try_iter().map(change).collect::<Vec<_>>()
        };
        // The volume first, and it is said to be heard once.
        let each = |id| {
            [
                (id, Change::Percent(0)),
                (id, Change::Percent(10)),
                (id, Change::Muted(false)),
                (id, Change::Percent(12)),
            ]
        };
        assert_eq!(changes(&rx), [each(1), each(4)].concat());
        // Muted a moment ago, which was not seen yet.
        let (mut p, rx) = panel();
        found(&mut p, Some(speakers(40)), 0);
        p.event(clicked("mute.4"));
        p.event(slid(4, 50));
        let last = (4, Change::Muted(false));
        assert_eq!(changes(&rx).last(), Some(&last));
    }

    /// Where each slider of the last tree sent is, and how loud what it is for is.
    fn heard() -> Option<Vec<(u32, i32, Option<u8>)>> {
        fn look(node: &Node, into: &mut Vec<(u32, i32, Option<u8>)>) {
            match &node.kind {
                Kind::Column { children } | Kind::Row { children } => {
                    children.iter().for_each(|child| look(child, into));
                }
                Kind::Slider {
                    value,
                    sounds,
                    muted,
                    ..
                } => {
                    // It is told either way, and never both.
                    assert_eq!(*muted, sounds.is_none());
                    into.push((number(&node.id, "volume.").unwrap(), *value, *sounds));
                }
                _ => {}
            }
        }
        let FromPlugin::Ui { tree } = sent().pop()?.0 else {
            panic!()
        };
        assert_eq!(tree.check(), Ok(()));
        let mut all = Vec::new();
        look(&tree.root, &mut all);
        Some(all)
    }

    #[test]
    fn what_is_heard_is_seen_and_moves_no_slider() {
        let (mut p, _rx) = panel();
        let mut now = speakers(40);
        now[0].programs.truncate(3);
        now[0].programs.remove(0);
        found(&mut p, Some(now.clone()), 0);
        // Nothing is heard yet, which is told of what could be.
        let silent = [(1, 60, Some(0)), (4, 40, Some(0)), (3, 50, Some(0))];
        assert_eq!(heard().unwrap(), silent);
        // One that is not shown is nowhere.
        p.sounds(vec![(1, 90), (4, 70), (9, 100)]);
        let loud = [(1, 60, Some(90)), (4, 40, Some(70)), (3, 50, Some(0))];
        assert_eq!(heard().unwrap(), loud);
        p.sounds(vec![(1, 90), (4, 70)]);
        assert_eq!(heard(), None, "nothing new is nothing sent");
        // The person drags it: what is heard comes with where they put it, also before Windows did it.
        p.event(slid(4, 55));
        assert_eq!(heard().unwrap()[1], (4, 55, Some(70)));
        p.sounds(vec![(1, 90), (4, 0)]);
        assert_eq!(heard().unwrap()[1], (4, 55, Some(0)));
        found(&mut p, Some(now.clone()), 0);
        assert_eq!(heard(), None);
        // Muted, it is not heard, and that shows with the press. The others are.
        p.event(clicked("mute.4"));
        assert_eq!(heard().unwrap()[1], (4, 55, None));
        p.sounds(vec![(1, 90), (4, 25)]);
        assert_eq!(heard(), None, "the mute is still on its way");
        // Set louder it is to be heard again, and shows that as soon.
        p.event(slid(4, 60));
        assert_eq!(heard().unwrap()[1], (4, 60, Some(25)));
        p.event(clicked("mute.4"));
        assert_eq!(heard().unwrap()[1], (4, 60, None));
        now[0].muted = true;
        found(&mut p, Some(now), 0);
        let muted = heard().unwrap();
        assert_eq!((muted[0].2, muted[1].2), (None, None));
        p.sounds(vec![]);
        assert_eq!(heard(), None);
        p.close();
        p.sounds(vec![(1, 90)]);
        assert_eq!(heard(), None);
    }

    #[test]
    fn a_device_shows_what_was_heard_while_another_was_chosen() {
        let (mut p, _rx) = panel();
        p.sounds(vec![(1, 30)]);
        assert_eq!(drawn().unwrap(), ["正在读取音量…"]);
        let mut two = speakers(40);
        two.push(device(7, "耳机", false, vec![]));
        found(&mut p, Some(two), 0);
        assert_eq!(heard().unwrap()[0], (1, 60, Some(30)));
        p.sounds(vec![(1, 30), (7, 80)]);
        assert_eq!(heard(), None);
        p.event(choose(7));
        assert_eq!(heard().unwrap(), [(7, 60, Some(80))]);
        p.sounds(vec![(1, 50)]);
        assert_eq!(heard().unwrap(), [(7, 60, Some(0))]);
        p.event(choose(1));
        assert_eq!(heard().unwrap()[0], (1, 60, Some(50)));
    }

    #[test]
    fn each_picture_is_asked_for_once() {
        let (ask, asked) = channel();
        let mut p = Panel::new(Host::default().remote(), channel().0, ask, HashMap::new());
        let mut now = speakers(40);
        now[0].programs[0].icon = Icon::Shell("web".into());
        found(&mut p, Some(now.clone()), 0);
        let icons: Vec<(u32, Icon)> = asked.try_iter().collect();
        let numbers = icons.iter().map(|(id, _)| *id);
        assert!(numbers.eq(1..=4), "{icons:?}");
        let web = icons.iter().find(|(_, i)| *i == Icon::Shell("web".into()));
        let web = web.unwrap().0;
        // Two of the same picture have the same one.
        let FromPlugin::Ui { tree } = sent().pop().unwrap().0 else {
            panic!()
        };
        for id in ["icon.2", "icon.4"] {
            let picture = PictureId(web);
            let picture = Picture::Sent { picture };
            assert_eq!(tree.find(id).unwrap().kind, Kind::Icon { picture });
        }
        p.typed("web");
        found(&mut p, Some(now), 0);
        assert_eq!(asked.try_iter().count(), 0);
        sent();
        assert!(p.picture(web, b"png"));
        let picture = PictureId(web);
        assert_eq!(sent(), [(FromPlugin::Picture { picture }, b"png".to_vec())]);
        p.close();
        assert!(!p.picture(web, b"png") && sent().is_empty());
    }

    #[test]
    fn a_picture_that_is_kept_comes_before_the_tree() {
        let (ask, asked) = channel();
        let mut now = speakers(40);
        now[0].programs[0].icon = Icon::Shell("web".into());
        let kept = HashMap::from([(Icon::Shell("web".into()), Arc::from(*b"kept"))]);
        let mut p = Panel::new(Host::default().remote(), channel().0, ask, kept);
        found(&mut p, Some(now), 0);
        let out = sent();
        let (FromPlugin::Picture { picture }, png) = &out[0] else {
            panic!("{out:?}")
        };
        assert_eq!((png.as_slice(), out.len()), (&b"kept"[..], 2));
        let picture = Picture::Sent { picture: *picture };
        let FromPlugin::Ui { tree } = &out[1].0 else {
            panic!("{out:?}")
        };
        assert_eq!(tree.find("icon.2").unwrap().kind, Kind::Icon { picture });
        assert_eq!(asked.try_iter().count(), 4, "it may be too old");
    }

    #[test]
    fn a_long_name_stays_on_its_line() {
        let name = "Microsoft Edge WebView2 Runtime";
        for (name, apart, line) in [
            ("Music", None, "Music"),
            (name, None, "Microsoft Edge WebView2 Run…"),
            (name, Some(50), "实际 50% · Microsoft Edge W…"),
            (
                "一二三四五六七八九十一二三四",
                None,
                "一二三四五六七八九十一二三四",
            ),
            (
                "一二三四五六七八九十一二三四五",
                None,
                "一二三四五六七八九十一二三…",
            ),
        ] {
            assert_eq!(fitting(name, apart), line);
        }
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
        p.typed("a");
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
        assert_eq!(drawn().unwrap(), [wait, "<耳机>"]);
        // There is none.
        found(&mut p, Some(other()), 0);
        assert_eq!(drawn().unwrap()[0], "耳机 60% [静音 mute.7]");
        // The chosen one.
        let mut two = speakers(40);
        two.extend(other());
        found(&mut p, Some(two), 0);
        p.event(choose(7));
        missing(&mut p, speakers(40));
        assert_eq!(drawn().unwrap(), [wait, "<扬声器 · 默认>"]);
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
        now[2] = "Music 80% off [稍候 wait.5 off]".into();
        now[3] = "web 55% off [稍候 wait.4 off]".into();
        assert_eq!(drawn().unwrap(), now);
        p.sounds(vec![(4, 90), (5, 50)]);
        assert_eq!(drawn(), None, "disabled sliders stay silent");
        p.typed("music");
        assert_eq!(drawn().unwrap()[..1], now[2..3]);
        p.typed("");
        drawn();
        // What was refused for that goes back.
        p.event(slid(4, 90));
        assert_eq!(drawn().unwrap()[3], "web 90% off [稍候 wait.4 off]");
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
        assert_eq!(drawn().unwrap()[3], "web 60% off [稍候 wait.4 off]");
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
        assert_eq!(web(), "web ? off [稍候 wait.4 off]");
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
        p.typed("browser");
        assert_eq!(drawn().unwrap()[..1], ["有应用读取不到，正在重试…"]);
        some[0].whole = true;
        found(&mut p, Some(some), 0);
        assert_eq!(drawn().unwrap()[..1], ["没有匹配的应用"]);
    }

    #[test]
    #[ignore = "writes the panels of the store's pictures: tools/shots.ps1"]
    fn store_shots() {
        use ft_plugin_run::shots::{sample, Shots};
        let Some(mut shots) = Shots::of("volume") else {
            return;
        };
        let (ask, asked) = channel();
        let mut p = Panel::new(Host::default().remote(), channel().0, ask, HashMap::new());
        let all = [
            ("music", program(3, "音乐", 65, true)),
            ("game", program(4, "游戏", 40, true)),
            ("talk", program(5, "语音通话", 90, true)),
            ("web", program(6, "浏览器", 30, false)),
        ];
        let icon = |name: &str| Icon::Shell(format!("app-{name}.png"));
        let programs = all.map(|(name, program)| Program {
            icon: icon(name),
            ..program
        });
        let mut devices = vec![
            device(1, "扬声器", true, programs.into()),
            device(2, "耳机", false, vec![]),
        ];
        for device in &mut devices {
            device.icon = icon("speaker");
        }
        let mut shoot = |p: &mut Panel, name, typed| {
            for (id, icon) in asked.try_iter() {
                let Icon::Shell(file) = icon else { panic!() };
                p.picture(id, &sample(&file));
            }
            shots.take(sent());
            shots.save(name, typed);
        };
        found(&mut p, Some(devices.clone()), 0);
        devices[0].programs[3].muted = true;
        found(&mut p, Some(devices.clone()), 0);
        p.sounds(vec![(1, 81), (3, 74), (5, 52)]);
        shoot(&mut p, "programs", "");
        p.typed("音乐 80");
        shoot(&mut p, "typed", "音乐 80");
    }
}
