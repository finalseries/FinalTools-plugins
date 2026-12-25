//! The panel: the song and its cover, the transport, the volume of each output, and the zones to choose from. Before
//! that, what is needed to reach a Roon Server.

mod side;

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::{FromPlugin, Level, PictureId};
use ft_plugin_guest::core::ui::{Event, Kind, ListRow, Node, Picture, RowButton, TextStyle, Tree};
use ft_plugin_guest::Remote;
use serde_json::Value;

use crate::browse::{Heard, Item, Page, Step};
use crate::keys::{Combo, Keys, Press};
use crate::link::{Input, News, Order};
use crate::sood::Server;
use crate::thumbs::Thumbs;
use crate::zones::{clean, near, Again, Lines, Output, Playing, Settings, State, Zone, Zones};

use side::Side;

const COVER: PictureId = PictureId(1);
/// Rows of zones and of servers, and outputs of one zone: far more than a house has, and few enough for the host.
const MOST: usize = 100;
/// Rows of what was found. Who has not seen it by then searches for it better.
const MOST_FOUND: usize = 500;
/// How long to wait for the server to tell a volume that was sent. It may never: when the output does not obey, or
/// when somebody else was quicker.
const REPORT: Duration = Duration::from_secs(2);
/// Characters of a song's name, and of each line about it.
const LINE: usize = 80;

pub struct Panel {
    remote: Remote,
    orders: Sender<Input>,
    view: View,
    /// An output of the zone that is shown. A zone that is grouped anew is another one, with this output in it.
    chosen: Option<String>,
    /// The cover that was asked for last, and whether one is there to show.
    cover: Option<String>,
    has_cover: bool,
    /// The volume on its way to each output. Until it is there a press on that output's volume does nothing: one is
    /// counted from what is shown, and what is shown is what the server says.
    aims: BTreeMap<String, Aim>,
    asks: u64,
    search: Search,
    side: Option<Side>,
    /// The transfer that is on its way, and the output to show once it is done. None when the person went on to
    /// something else in the meantime.
    moving: Option<(u64, String)>,
    thumbs: Thumbs,
    /// The hotkeys, and those of them that another program has. None until they are told.
    keys: Option<(Keys, Vec<Press>)>,
    /// The song that is shown, with its zone, and how many there were: the slider of one is not the next one's.
    song: (Option<Song>, u64),
    /// How many are to be played, how far this one is, and how long all take. With another number, and from the start
    /// again, it is the same song after it or before it.
    place: (u64, f64, Option<f64>),
    /// What Roon calls zones, outputs and servers, by the number their components have here. A number stays its owner's
    /// for as long as the panel is open, so a press on something that is gone is a press on nothing else.
    names: Vec<String>,
    drawn: Option<Tree>,
    closed: bool,
}

type Song = (String, Lines, Option<f64>);

#[derive(Default)]
struct Search {
    /// What the field was given, and what is in it now.
    given: String,
    typed: String,
    /// Counts the lists of all searches, so that a press on a row of one before is not one on this one's.
    lists: u64,
    /// None while there is nothing but the field.
    found: Option<Found>,
}

/// The place in what was found.
struct Found {
    text: String,
    /// What is being done by the step that is on its way, when it is more than a way to another list.
    doing: Option<String>,
    /// The last request, and whether it is a step that has no answer yet.
    ask: u64,
    open: bool,
    /// The list's among all.
    number: u64,
    page: Option<Page>,
    /// The level of the first list: there is no way back from there.
    top: u64,
}

/// A volume that was sent.
struct Aim {
    ask: u64,
    to: f64,
    at: Instant,
}

enum View {
    Looking,
    Found {
        servers: Vec<Server>,
        failed: Option<String>,
    },
    Waiting(String),
    Refused(String),
    Lost,
    Zones(Zones),
}

impl Panel {
    pub fn new(remote: Remote, orders: Sender<Input>) -> Panel {
        Panel {
            remote,
            orders,
            view: View::Looking,
            chosen: None,
            cover: None,
            has_cover: false,
            aims: BTreeMap::new(),
            asks: 0,
            search: Search::default(),
            side: None,
            moving: None,
            thumbs: Thumbs::default(),
            keys: None,
            song: (None, 0),
            place: (0, 0.0, None),
            names: Vec::new(),
            drawn: None,
            closed: false,
        }
    }

    /// The output that was chosen before. Told ahead of any zones.
    pub fn choose(&mut self, output: Option<String>) {
        self.chosen = output;
    }

    /// Nothing is sent from here on: the next tree would be the next panel's.
    pub fn close(&mut self) {
        self.closed = true;
    }

    pub fn news(&mut self, news: News) {
        if self.closed {
            return;
        }
        self.view =
            match news {
                News::Looking => View::Looking,
                News::Found { servers, failed } => View::Found { servers, failed },
                News::Waiting { server } => View::Waiting(server),
                News::Refused(why) => View::Refused(why),
                News::Lost => View::Lost,
                News::Zones(zones) => {
                    self.first_choice(&zones);
                    self.aims.retain(|id, aim| {
                        let volume = zones.output(id).and_then(|o| o.volume.as_ref());
                        !volume
                            .and_then(|v| v.value)
                            .is_some_and(|v| near(v, aim.to))
                    });
                    View::Zones(zones)
                }
                News::Volume { done: true, .. } => return,
                News::Volume { ask, .. } => return self.aims.retain(|_, a| a.ask != ask),
                News::Queue { ask, items } => return self.queued(ask, items),
                News::Thumb { ask, picture } => return self.thumb(ask, picture),
                News::Moved { ask } => {
                    let Some((_, output)) = self.moving.take_if(|m| m.0 == ask) else {
                        return;
                    };
                    self.order(Order::Keep(output.clone()));
                    self.chosen = Some(output);
                    self.close_side();
                    self.want_cover();
                    return self.draw();
                }
                News::Browse { ask, heard } => return self.heard(ask, heard),
                News::Keys { keys, taken, kept } => {
                    self.know_keys(&keys);
                    self.keys = Some((keys, taken));
                    match kept {
                        Some(true) => self.remote.notify("快捷键已保存", Level::Info),
                        Some(false) => self.remote.notify(
                            "快捷键没有保存好，下次启动时可能还是原来的。请再保存一次",
                            Level::Warning,
                        ),
                        None => {}
                    }
                    return self.draw();
                }
                News::Unkept => return self.remote.notify(
                    "没能保存现在的播放区域。重新启动 FinalTools 后，快捷键可能还是控制之前那个",
                    Level::Warning,
                ),
                News::Failed => return self.remote.notify("Roon 没有执行这个操作", Level::Warning),
                News::Cover { key, picture } => {
                    // A song later, it is the wrong one.
                    if self.cover.as_ref() != Some(&key) {
                        return;
                    }
                    self.has_cover = picture.is_some();
                    if let Some(picture) = picture {
                        self.remote
                            .send(&FromPlugin::Picture { picture: COVER }, &picture);
                    }
                    return self.draw();
                }
            };
        if !matches!(self.view, View::Zones(_)) {
            // Asked for again when there is a server again.
            self.cover = None;
            self.aims.clear();
            self.thumbs.lost();
        }
        self.keep_side();
        if self.shown().is_none() {
            self.search.found = None;
            // The field goes, and comes back with what was in it.
            self.search.given = clean(&self.search.typed);
        }
        self.want_cover();
        self.draw();
    }

    /// With nothing chosen before: the only zone, or the only one that plays. It stays chosen when another starts.
    fn first_choice(&mut self, zones: &Zones) {
        if self.chosen.is_some() {
            return;
        }
        let only = zones.only();
        self.chosen = only.and_then(|z| z.outputs.first()).map(|o| o.id.clone());
        if let Some(output) = &self.chosen {
            // The next panel chooses anew, but a hotkey is for this one.
            self.order(Order::Shown(output.clone()));
        }
    }

    fn shown(&self) -> Option<&Zone> {
        match &self.view {
            View::Zones(zones) => zones.with(self.chosen.as_ref()?),
            _ => None,
        }
    }

    fn want_cover(&mut self) {
        let playing = self.shown().and_then(|z| z.playing.as_ref());
        let wanted = playing.and_then(|p| p.image.clone());
        if wanted == self.cover {
            return;
        }
        self.cover = wanted;
        match &self.cover {
            // The one before stays until this one is there, so that the panel does not jump.
            Some(key) => self.order(Order::Cover(key.clone())),
            None => self.has_cover = false,
        }
    }

    fn want_thumbs<'a>(&mut self, keys: impl Iterator<Item = &'a str>) {
        for (key, ask) in self.thumbs.want(keys) {
            self.order(Order::Thumb { key, ask });
        }
    }

    fn thumb(&mut self, ask: u64, picture: Option<Vec<u8>>) {
        let (place, show) = self.thumbs.came(ask, picture.is_some());
        if let (Some(place), Some(bytes)) = (place, picture) {
            self.remote
                .send(&FromPlugin::Picture { picture: place }, &bytes);
        }
        if show {
            self.draw();
        }
    }

    fn order(&self, order: Order) {
        let _ = self.orders.send(Input::Order(order));
    }

    pub fn event(&mut self, event: Event) {
        match event {
            Event::Clicked { id } => match id.split_once('.') {
                None if id == "leave" => self.order(Order::Leave),
                None if id == "search" => self.search(),
                None if id == "close" => self.search.found = None,
                None if ["queue", "devices", "keys"].contains(&id.as_str()) => self.open_side(&id),
                None if id == "save-keys" => self.save_keys(),
                None if id == "close-side" => self.close_side(),
                None => {}
                Some((what @ ("back" | "more"), list)) => self.browse(what, list),
                Some((what, number)) => {
                    let name = number.parse().ok().and_then(|n: usize| self.names.get(n));
                    if let Some(name) = name.cloned() {
                        self.pressed(what, name);
                    }
                }
            },
            Event::Changed { id, value } if id == "text" => self.search.typed = value,
            Event::Submitted { id, value } if id == "text" => {
                self.search.typed = value;
                self.search();
            }
            Event::Changed { id, value } => self.type_keys(&id, value),
            Event::Submitted { id, value } if id.starts_with(side::KEY) => {
                self.type_keys(&id, value);
                self.save_keys();
            }
            Event::Submitted { id, value } if id == "address" => {
                let address = clean(&value);
                if !address.is_empty() {
                    self.order(Order::Address(address));
                }
            }
            Event::Slid { id, value, done } if done => self.seek(&id, value),
            Event::RowClicked { list, row } if list == "found" => self.opened(&row),
            Event::RowClicked { list, row } if list == "queued" => self.play_from(&row),
            Event::RowClicked { list, row } if list == "joinable" || list == "targets" => {
                self.device(&list, &row, "");
            }
            Event::RowButton { list, row, button } => self.device(&list, &row, &button),
            Event::RowClicked { list, row } => {
                let Some(number) = row.parse::<usize>().ok() else {
                    return;
                };
                match &self.view {
                    View::Found { servers, .. } if list == "servers" => {
                        let id = self.names.get(number);
                        if let Some(server) = servers.iter().find(|s| Some(&s.id) == id) {
                            self.order(Order::Choose(server.clone()));
                        }
                    }
                    View::Zones(zones)
                        if list == "zones"
                            && self.search.found.is_none()
                            && self.side.is_none() =>
                    {
                        let zone = self.names.get(number);
                        let zone = zones.all.iter().find(|z| Some(&z.id) == zone);
                        if let Some(output) = zone.and_then(|z| z.outputs.first()) {
                            let output = output.id.clone();
                            self.order(Order::Keep(output.clone()));
                            self.chosen = Some(output);
                            self.moving = None;
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        self.want_cover();
        self.draw();
    }

    /// The button's id says what it does, so that a press made just as things changed elsewhere does not do the
    /// opposite.
    fn pressed(&mut self, button: &str, of: String) {
        let what = match button {
            "play" => "play",
            "pause" => "pause",
            "stop" => "stop",
            "previous" => "previous",
            "next" => "next",
            _ => {
                return match setting(button) {
                    Some((name, to)) => self.order(Order::Setting { zone: of, name, to }),
                    None => self.sound(button, of),
                };
            }
        };
        self.order(Order::Control { zone: of, what });
    }

    /// A hotkey was pressed while this panel is open. False when it is not any more, or when there may be zones in a
    /// moment: then nothing is done.
    pub fn hotkey(&self, press: Press, by: Instant) -> bool {
        if self.closed || matches!(self.view, View::Looking | View::Lost) {
            return false;
        }
        let done = match self.shown() {
            Some(zone) => zone.pressed(press).map(|what| (zone.id.clone(), what)),
            None => Err("还没有连上 Roon，或没有选择播放区域"),
        };
        match done {
            Ok((zone, what)) => self.order(Order::Press { zone, what, by }),
            Err(why) => self.remote.notify(why, Level::Warning),
        }
        true
    }

    fn seek(&mut self, id: &str, to: i32) {
        let same = id.strip_prefix("seek.") == Some(self.song.1.to_string().as_str());
        if let Some(zone) = self.shown().filter(|z| same && z.seek) {
            let zone = zone.id.clone();
            self.order(Order::Seek { zone, to });
        }
    }

    /// What was typed after the keyword in the input window.
    pub fn input(&mut self, text: &str) {
        self.search.given = clean(text);
        self.search.typed = self.search.given.clone();
        self.draw();
    }

    fn search(&mut self) {
        let text = clean(&self.search.typed);
        if text.is_empty() || self.shown().is_none() {
            return;
        }
        self.close_side();
        self.moving = None;
        self.search.found = Some(Found {
            text: text.clone(),
            doing: None,
            ask: 0,
            open: false,
            number: 0,
            page: None,
            top: 0,
        });
        self.step(Step::Search(text));
    }

    /// Nothing while another step is on its way: it was pressed on a list that is about to go.
    fn step(&mut self, step: Step) {
        let output = self.chosen.clone();
        let (Some(output), Some(found)) = (output, &mut self.search.found) else {
            return;
        };
        if found.open {
            return;
        }
        self.asks += 1;
        let ask = self.asks;
        (found.ask, found.open) = (ask, true);
        self.order(Order::Browse { output, step, ask });
    }

    /// A button under a list, with the number of that list: pressed twice, the second is not one under the next.
    fn browse(&mut self, button: &str, list: &str) {
        let found = self.search.found.as_mut();
        let Some(found) = found.filter(|f| list.parse() == Ok(f.number)) else {
            return;
        };
        match button {
            "back" if found.deeper() => self.step(Step::Back),
            "more" if !found.open => {
                let Some(page) = &found.page else { return };
                self.asks += 1;
                let (level, from, ask) = (page.level, page.loaded, self.asks);
                (found.ask, found.open) = (ask, true);
                self.order(Order::More { level, from, ask });
            }
            _ => {}
        }
    }

    fn opened(&mut self, row: &str) {
        let still = self.search.found.as_ref().filter(|f| !f.open);
        let item = still.and_then(|found| {
            let (number, row) = row.split_once('.')?;
            let same = number.parse() == Ok(found.number);
            let item: usize = row.parse().ok()?;
            found.page.as_ref().filter(|_| same)?.items.get(item)
        });
        let Some(item) = item.cloned() else { return };
        if let Some(key) = item.key {
            self.step(Step::Open(key));
            if let Some(found) = self.search.found.as_mut().filter(|_| item.action) {
                found.doing = Some(item.title);
            }
        }
    }

    fn heard(&mut self, ask: u64, heard: Heard) {
        let mut covers: Vec<String> = Vec::new();
        let Some(found) = self.search.found.as_mut().filter(|f| f.ask == ask) else {
            return;
        };
        found.open = false;
        let done = found
            .doing
            .take()
            .map(|what| format!("{what}：已交给 Roon"));
        let mut back = false;
        match heard {
            Heard::Page(page) => {
                if found.page.is_none() {
                    found.top = page.level;
                }
                self.search.lists += 1;
                found.number = self.search.lists;
                covers.extend(page.items.iter().filter_map(|i| i.image.clone()));
                found.page = Some(page);
                self.said(done);
            }
            Heard::More(more) => {
                if let Some(page) = &mut found.page {
                    // The list may be another length by now. One that gives nothing more is at its end.
                    page.count = match more.loaded > page.loaded {
                        true => more.count,
                        false => page.loaded,
                    };
                    page.loaded = page.loaded.max(more.loaded);
                    page.items.extend(more.items);
                    covers.extend(page.items.iter().filter_map(|i| i.image.clone()));
                }
            }
            // Back from what can be done to the list it was chosen in.
            Heard::Done => {
                back = done.is_some() && found.deeper();
                if found.page.is_none() {
                    // A search that ended without a list.
                    self.search.found = None;
                }
                self.said(done);
            }
            Heard::Said { text, error } => {
                if found.page.is_none() {
                    self.search.found = None;
                }
                let level = if error { Level::Warning } else { Level::Info };
                self.remote.notify(&short(&text), level);
            }
            Heard::Failed => {
                self.remote.notify("Roon 没有执行这个操作", Level::Warning);
                // Where the server is now is not known, and the keys of the list may be old.
                self.search.found = None;
            }
        }
        if !covers.is_empty() {
            self.want_thumbs(covers.iter().map(String::as_str));
        }
        if back {
            self.step(Step::Back);
        }
        self.draw();
    }

    fn said(&self, text: Option<String>) {
        if let Some(text) = text {
            self.remote.notify(&text, Level::Info);
        }
    }

    fn sound(&mut self, button: &str, output: String) {
        let View::Zones(zones) = &self.view else {
            return;
        };
        let volume = zones.output(&output).and_then(|o| o.volume.as_ref());
        let Some(volume) = volume else {
            return;
        };
        let order = match button {
            "up" | "down" if volume.blind() => {
                let up = button == "up";
                Order::Nudge { output, up }
            }
            "up" | "down" => {
                let up = button == "up";
                let to = volume.value.and_then(|v| volume.stepped(v, up));
                let waits = |a: &Aim| a.at.elapsed() < REPORT;
                let (Some(to), false) = (to, self.aims.get(&output).is_some_and(waits)) else {
                    return;
                };
                self.asks += 1;
                let (ask, at) = (self.asks, Instant::now());
                self.aims.insert(output.clone(), Aim { ask, to, at });
                Order::Volume { output, to, ask }
            }
            "mute" | "unmute" => {
                let on = button == "mute";
                Order::Mute { output, on }
            }
            _ => return,
        };
        self.order(order);
    }

    pub fn draw(&mut self) {
        if self.closed {
            return;
        }
        let zone = self.shown();
        let now = zone.and_then(|z| Some((z, z.playing.as_ref()?)));
        let song = now.map(|(z, now)| (z.id.clone(), now.lines.clone(), now.length));
        let place = |(z, now): (&Zone, &Playing)| {
            let position = now.position.unwrap_or(0.0);
            (z.queue.unwrap_or(0), position, z.left)
        };
        let place = now.map(place).unwrap_or_default();
        let (was, length) = (self.place, now.and_then(|(_, now)| now.length));
        let (lower, start) = (place.1 < was.1, place.1 == 0.0);
        let again = match place.0.cmp(&was.0) {
            Ordering::Less => lower || start,
            Ordering::Equal => false,
            Ordering::Greater if lower => true,
            // Neither has begun: it is the one before when this song came on top, and else another was queued. Not
            // told how long all take, it may be the one before: rather a slider that has to be moved again than one
            // that moves another song.
            Ordering::Greater => match (place.2, was.2, length) {
                (Some(now), Some(then), Some(length)) => {
                    start && place.0 == was.0 + 1 && (now - then - length).abs() < 1.0
                }
                _ => start,
            },
        };
        self.place = place;
        if song != self.song.0 || again {
            self.song = (song, self.song.1 + 1);
        }
        let tree = self.tree();
        if self.drawn.as_ref() != Some(&tree) {
            self.remote.ui(tree.clone());
            self.drawn = Some(tree);
        }
    }

    fn tree(&mut self) -> Tree {
        let keys = self
            .side
            .as_ref()
            .and_then(|s| s.hotkeys(self.keys.as_ref()));
        if let Some(children) = keys {
            let root = node("all", Kind::Column { children });
            return Tree { root };
        }
        let mut lines = Vec::new();
        let mut names = std::mem::take(&mut self.names);
        let mut number = |name: &str| match names.iter().position(|n| n == name) {
            Some(known) => known,
            None => {
                names.push(name.into());
                names.len() - 1
            }
        };
        match &self.view {
            View::Looking => lines.push(hint("state", "正在连接 Roon Server…")),
            View::Lost => {
                lines.push(hint("state", "和 Roon Server 的连接断了，正在重连…"));
                lines.push(leave());
            }
            View::Refused(why) => {
                lines.push(hint("state", &format!("Roon Server 不接受这个扩展：{why}")));
                lines.push(leave());
            }
            View::Waiting(server) => {
                lines.push(title("还差一步：在 Roon 里启用"));
                let how = format!("打开 Roon 的「设置 → 扩展」，在「FinalTools」旁边按「启用」。这里会自动继续。\n正在等：{server}");
                lines.push(hint("state", &how));
                lines.push(leave());
            }
            View::Found { servers, failed } => {
                found(&mut lines, servers, failed.as_deref(), &mut number)
            }
            View::Zones(zones) => {
                let shown = self.chosen.as_ref().and_then(|o| zones.with(o));
                if shown.is_some() {
                    lines.push(self.search.field());
                }
                let found = self.search.found.as_ref().filter(|_| shown.is_some());
                let side = self.side.as_ref();
                if let Some(found) = found {
                    found.draw(&mut lines, &self.thumbs);
                } else if let (Some(side), Some(zone)) = (side, shown) {
                    side.draw(&mut lines, zones, zone, &self.thumbs, &mut number);
                } else if let Some(zone) = shown {
                    playing(&mut lines, zone, self.has_cover, self.song.1, &mut number);
                    let children = vec![
                        press("queue", "播放队列", true),
                        press("devices", "设备与分组", true),
                        press("keys", "快捷键", true),
                    ];
                    lines.push(node("sides", Kind::Row { children }));
                }
                let others = shown.is_none() || zones.all.len() > 1;
                if zones.all.is_empty() {
                    lines.push(hint(
                        "state",
                        "没有可用的播放区域。请在 Roon 的「设置 → 音频」里启用一个设备。",
                    ));
                } else if others && found.is_none() && side.is_none() {
                    if shown.is_some() {
                        lines.push(node("over-zones", Kind::Divider));
                    }
                    lines.push(hint(
                        "choose",
                        if shown.is_some() {
                            "播放区域"
                        } else {
                            "选择播放区域"
                        },
                    ));
                    let rows = zones.all.iter().take(MOST).map(|z| {
                        let now = shown.is_some_and(|s| s.id == z.id);
                        row(
                            number(&z.id),
                            &z.name,
                            song(z),
                            if now { "正在显示" } else { state(z) },
                        )
                    });
                    let rows = rows.collect();
                    lines.push(node("zones", Kind::List { rows }));
                }
                lines.push(leave());
            }
        }
        self.names = names;
        if self.shown().is_none() {
            let children = vec![press("keys", "快捷键", true)];
            lines.push(node("sides", Kind::Row { children }));
        }
        Tree {
            root: node("all", Kind::Column { children: lines }),
        }
    }
}

impl Search {
    fn field(&self) -> Node {
        let field = Kind::TextField {
            value: self.given.clone(),
            placeholder: "搜索专辑、艺术家、歌曲…".into(),
            masked: false,
        };
        let children = vec![
            node("text", field),
            press("search", "搜索", !clean(&self.typed).is_empty()),
        ];
        node("search-row", Kind::Row { children })
    }
}

impl Found {
    /// Whether there is a way back to another list of this search.
    fn deeper(&self) -> bool {
        self.page.as_ref().is_some_and(|p| p.level > self.top)
    }

    fn draw(&self, lines: &mut Vec<Node>, thumbs: &Thumbs) {
        let Some(page) = &self.page else {
            lines.push(hint("state", "正在搜索…"));
            lines.push(press("close", "关闭搜索", true));
            return;
        };
        lines.push(match page.level == self.top {
            true => title(&format!("「{}」的搜索结果", short(&self.text))),
            false => title(&short(&page.title)),
        });
        if page.items.is_empty() {
            lines.push(hint("state", "没有找到"));
        } else {
            let row = |(n, item): (usize, &Item)| ListRow {
                id: format!("{}.{n}", self.number),
                icon: thumbs.of(item.image.as_ref()),
                title: short(&item.title),
                subtitle: short(&item.subtitle),
                right: String::new(),
                buttons: vec![],
            };
            let rows = page.items.iter().take(MOST_FOUND).enumerate().map(row);
            let rows = rows.collect();
            lines.push(node("found", Kind::List { rows }));
        }
        let mut children = Vec::new();
        if self.deeper() {
            children.push(press(&format!("back.{}", self.number), "返回", true));
        }
        if page.loaded < page.count && page.loaded < MOST_FOUND {
            children.push(press(&format!("more.{}", self.number), "更多", true));
        }
        children.push(press("close", "关闭搜索", true));
        lines.push(node("found-row", Kind::Row { children }));
    }
}

fn found(
    lines: &mut Vec<Node>,
    servers: &[Server],
    failed: Option<&str>,
    number: &mut impl FnMut(&str) -> usize,
) {
    if let Some(address) = failed {
        lines.push(hint("failed", &format!("连接不到 {address}，正在重试…")));
    }
    if servers.is_empty() {
        lines.push(title("没有找到 Roon Server"));
        lines.push(hint(
            "state",
            "请确认它已经开着，而且和这台电脑在同一个局域网。会一直自动寻找；也可以填它的地址，按 Enter。",
        ));
    } else {
        lines.push(hint("state", "选择要控制的 Roon Server"));
        let rows = servers.iter().take(MOST);
        let rows = rows.map(|s| row(number(&s.id), &clean(&s.name), &s.at.ip().to_string(), ""));
        let rows = rows.collect();
        lines.push(node("servers", Kind::List { rows }));
    }
    let field = Kind::TextField {
        value: String::new(),
        placeholder: "地址或 地址:端口，例如 192.168.1.10:9330".into(),
        masked: false,
    };
    lines.push(node("address", field));
}

/// The song, the transport and the volumes of the zone that is shown.
fn playing(
    lines: &mut Vec<Node>,
    zone: &Zone,
    has_cover: bool,
    count: u64,
    number: &mut impl FnMut(&str) -> usize,
) {
    if let Some(now) = &zone.playing {
        if has_cover && now.image.is_some() {
            let picture = Picture::Sent { picture: COVER };
            lines.push(node(
                "cover",
                Kind::Picture {
                    picture,
                    caption: String::new(),
                    large: false,
                    spots: Vec::new(),
                },
            ));
        }
        let name = now.lines.line1.as_deref().unwrap_or("未知曲目");
        lines.push(title(&short(name)));
        let by = by(&now.lines);
        if !by.is_empty() {
            lines.push(hint("by", &by));
        }
        lines.extend(progress(now, zone.seek.then_some(count)));
    } else {
        lines.push(title("没有在播放"));
    }
    lines.push(hint("zone", &format!("{} · {}", zone.name, state(zone))));
    let of = number(&zone.id);
    let middle = match zone.state {
        // Radio may have no pause.
        State::Playing | State::Loading if zone.pause => button("pause", of, "暂停", true),
        State::Playing | State::Loading => button("stop", of, "停止", true),
        _ => button("play", of, "播放", zone.play),
    };
    let children = vec![
        button("previous", of, "上一首", zone.previous),
        middle,
        button("next", of, "下一首", zone.next),
    ];
    lines.push(node("transport", Kind::Row { children }));
    lines.extend(zone.settings.map(|s| settings(s, of)));
    for output in zone.outputs.iter().take(MOST) {
        lines.extend(sound(output, number(&output.id)));
    }
}

/// Each says what is, and is called after what a press makes of it.
fn settings(now: Settings, of: usize) -> Node {
    let shuffle = match now.shuffle {
        true => ("shuffle-off", "随机：开"),
        false => ("shuffle-on", "随机：关"),
    };
    let again = match now.again {
        Again::Disabled => ("loop-all", "循环：关"),
        Again::Loop => ("loop-one", "循环：全部"),
        Again::LoopOne => ("loop-off", "循环：单曲"),
    };
    let radio = match now.radio {
        true => ("radio-off", "Roon Radio：开"),
        false => ("radio-on", "Roon Radio：关"),
    };
    let children = [shuffle, again, radio].map(|(does, label)| button(does, of, label, true));
    let children = children.into();
    node("settings", Kind::Row { children })
}

/// What a button of [`settings`] is for the server.
fn setting(button: &str) -> Option<(&'static str, Value)> {
    Some(match button {
        "shuffle-on" => ("shuffle", true.into()),
        "shuffle-off" => ("shuffle", false.into()),
        "loop-all" => ("loop", "loop".into()),
        "loop-one" => ("loop", "loop_one".into()),
        "loop-off" => ("loop", "disabled".into()),
        "radio-on" => ("auto_radio", true.into()),
        "radio-off" => ("auto_radio", false.into()),
        _ => return None,
    })
}

/// Classical music and musicals name everybody who sings.
fn short(text: &str) -> String {
    match text.char_indices().nth(LINE) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.into(),
    }
}

/// Whose a song is, and what it is from.
fn by(lines: &Lines) -> String {
    let lines = [&lines.line2, &lines.line3];
    let lines = lines.into_iter().filter_map(|l| l.as_deref()).map(short);
    lines.collect::<Vec<_>>().join(" · ")
}

fn time(seconds: f64) -> String {
    format!("{}:{:02}", seconds as u64 / 60, seconds as u64 % 60)
}

/// How far the song is, and with `slider` the number of the one to set it with. Nothing for one without an end.
fn progress(now: &Playing, slider: Option<u64>) -> Option<Node> {
    let length = now.length.filter(|l| *l > 0.0)?;
    let position = now.position.unwrap_or(0.0).clamp(0.0, length);
    let times = format!("{} / {}", time(position), time(length));
    let bar = match slider {
        // Whole seconds, and at least one.
        // Every FinalTools that takes this plug-in has sliders: 0.7.0, the last one without, speaks API 1 and refuses
        // a plug-in of API 2.
        Some(slider) if length >= 1.0 => {
            let kind = Kind::Slider {
                value: position as i32,
                min: 0,
                max: length as i32,
                step: 1,
                shown: false,
                unit: String::new(),
                enabled: true,
            };
            node(&format!("seek.{slider}"), kind)
        }
        _ => {
            let value = Some((position / length) as f32);
            node("bar", Kind::Progress { value })
        }
    };
    let children = vec![bar, hint("time", &times)];
    Some(node("progress", Kind::Row { children }))
}

/// An output's volume. Nothing for one whose volume is not Roon's to set.
fn sound(output: &Output, of: usize) -> Option<Node> {
    let volume = output.volume.as_ref()?;
    let text = match volume.shown() {
        Some(shown) if volume.muted == Some(true) => format!("{}  {shown}（已静音）", output.name),
        Some(shown) => format!("{}  {shown}", output.name),
        None => output.name.clone(),
    };
    let mut children = vec![
        text_line(&format!("volume.{of}"), &text, TextStyle::Body),
        button("down", of, "−", volume.may(false)),
        button("up", of, "+", volume.may(true)),
    ];
    children.extend(volume.muted.map(|muted| {
        if muted {
            button("unmute", of, "恢复", true)
        } else {
            button("mute", of, "静音", true)
        }
    }));
    Some(node(&format!("sound.{of}"), Kind::Row { children }))
}

fn state(zone: &Zone) -> &'static str {
    match zone.state {
        State::Playing => "正在播放",
        State::Paused => "已暂停",
        State::Loading => "正在载入",
        State::Stopped => "已停止",
    }
}

fn song(zone: &Zone) -> &str {
    let playing = zone.playing.as_ref();
    playing
        .and_then(|p| p.lines.line1.as_deref())
        .unwrap_or_default()
}

fn node(id: &str, kind: Kind) -> Node {
    Node {
        id: id.into(),
        kind,
    }
}

fn text_line(id: &str, text: &str, style: TextStyle) -> Node {
    let text = text.into();
    node(id, Kind::Text { text, style })
}

fn title(text: &str) -> Node {
    text_line("title", text, TextStyle::Title)
}

fn hint(id: &str, text: &str) -> Node {
    text_line(id, text, TextStyle::Hint)
}

fn button(does: &str, of: usize, label: &str, enabled: bool) -> Node {
    let label = label.into();
    node(
        &format!("{does}.{of}"),
        Kind::Button {
            label,
            enabled,
            strong: false,
        },
    )
}

fn press(id: &str, label: &str, enabled: bool) -> Node {
    let label = label.into();
    node(
        id,
        Kind::Button {
            label,
            enabled,
            strong: false,
        },
    )
}

fn leave() -> Node {
    press("leave", "更换 Roon Server", true)
}

fn row(number: usize, title: &str, subtitle: &str, right: &str) -> ListRow {
    ListRow {
        id: number.to_string(),
        icon: None,
        title: title.into(),
        subtitle: subtitle.into(),
        right: right.into(),
        buttons: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::zone;
    use ft_plugin_guest::{sent, Host};
    use serde_json::json;
    use std::sync::mpsc::{channel, Receiver};

    struct Test {
        panel: Panel,
        orders: Receiver<Input>,
        zones: Zones,
    }

    fn test(chosen: Option<&str>) -> Test {
        let (tx, orders) = channel();
        let mut panel = Panel::new(Host::default().remote(), tx);
        panel.choose(chosen.map(Into::into));
        Test {
            panel,
            orders,
            zones: Zones::default(),
        }
    }

    impl Test {
        fn told(&mut self, outcome: &str, body: Value) -> Vec<String> {
            self.zones.hear(outcome, &body);
            self.panel.news(News::Zones(self.zones.clone()));
            drawn()
        }

        fn click(&mut self, id: &str) -> Vec<Order> {
            self.panel.event(Event::Clicked { id: id.into() });
            self.ordered()
        }

        fn row(&mut self, list: &str, row: &str) -> Vec<Order> {
            self.panel.event(Event::RowClicked {
                list: list.into(),
                row: row.into(),
            });
            self.ordered()
        }

        fn ordered(&self) -> Vec<Order> {
            let order = |i| match i {
                Input::Order(order) => order,
                Input::Heard(..) => panic!(),
            };
            // Told with the first zone in nearly every test; one of them looks at it.
            let told = |o: &Order| !matches!(o, Order::Shown(_));
            self.orders.try_iter().map(order).filter(told).collect()
        }
    }

    /// The last tree sent since the call before, as lines of text; nothing when there is none.
    fn drawn() -> Vec<String> {
        let mut trees = sent().into_iter().filter_map(|(m, _)| match m {
            FromPlugin::Ui { tree } => Some(tree),
            _ => None,
        });
        let Some(tree) = trees.next_back() else {
            return vec![];
        };
        assert_eq!(tree.check(), Ok(()));
        let Kind::Column { children } = tree.root.kind else {
            panic!()
        };
        // The field to search with and the ways to the queue and the outputs are there with every zone.
        let field = |n: &&Node| n.id != "search-row" && n.id != "sides";
        children.iter().filter(field).map(said).collect()
    }

    fn said(node: &Node) -> String {
        match &node.kind {
            Kind::Row { children } => children.iter().map(said).collect::<Vec<_>>().join(" "),
            Kind::Text { text, .. } => text.clone(),
            Kind::Button { label, enabled, .. } if *enabled => format!("[{label} {}]", node.id),
            Kind::Button { label, .. } => format!("({label})"),
            Kind::Progress { value } => format!("{:.2}", value.unwrap()),
            Kind::Picture { .. } => "picture".into(),
            Kind::TextField { .. } => "field".into(),
            Kind::Divider => "---".into(),
            Kind::Slider { value, max, .. } => format!("<{value}/{max} {}>", node.id),
            Kind::List { rows } => {
                let row = |r: &ListRow| {
                    let buttons = r.buttons.iter().map(|b| format!(" [{} {}]", b.label, b.id));
                    let icon = if r.icon.is_some() { "*" } else { "" };
                    let buttons: String = buttons.collect();
                    format!(
                        "{icon}{}:{}/{}/{}{buttons}",
                        r.id, r.title, r.subtitle, r.right
                    )
                };
                rows.iter().map(row).collect::<Vec<_>>().join("; ")
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_only_zone_is_shown_with_all_there_is_to_press() {
        let mut t = test(None);
        let shown = t.told(
            "Subscribed",
            json!({"zones": [zone(1, "playing", "歌", 30)]}),
        );
        let expected = [
            "歌",
            "歌手 · 专辑",
            "0.32 1:05 / 3:20",
            "区域1 · 正在播放",
            "[上一首 previous.0] [暂停 pause.0] (下一首)",
            "音箱1  30 [− down.1] [+ up.1] [静音 mute.1]",
            "[更换 Roon Server leave]",
        ];
        assert_eq!(shown, expected);
        assert_eq!(t.ordered(), [Order::Cover("cover of 歌".into())]);
        let what = "pause";
        assert_eq!(
            t.click("pause.0"),
            [Order::Control {
                zone: "z1".into(),
                what
            }]
        );
        assert_eq!(t.click("leave"), [Order::Leave]);
        // Nothing new is nothing sent; neither is a press on what is not there.
        assert_eq!(t.told("Changed", json!({})), [""; 0]);
        assert_eq!(t.click("pause.9"), []);
        assert_eq!(t.click("up.0"), []);
        let radio = json!({"zones_changed": [{"zone_id": "z1", "display_name": "R", "state": "playing", "outputs": [{"output_id": "o1", "display_name": "固定"}]}]});
        let shown = t.told("Changed", radio);
        let expected = [
            "没有在播放",
            "R · 正在播放",
            "(上一首) [停止 stop.0] (下一首)",
            "[更换 Roon Server leave]",
        ];
        assert_eq!(shown, expected);
    }

    #[test]
    fn the_queues_settings_are_shown_and_changed() {
        let mut t = test(None);
        let mut told = zone(1, "playing", "A", 30);
        let steps = [
            (
                json!({"shuffle": false, "loop": "disabled", "auto_radio": true}),
                "[随机：关 shuffle-on.0] [循环：关 loop-all.0] [Roon Radio：开 radio-off.0]",
                [
                    ("shuffle", json!(true)),
                    ("loop", json!("loop")),
                    ("auto_radio", json!(false)),
                ],
            ),
            (
                json!({"shuffle": true, "loop": "loop", "auto_radio": false}),
                "[随机：开 shuffle-off.0] [循环：全部 loop-one.0] [Roon Radio：关 radio-on.0]",
                [
                    ("shuffle", json!(false)),
                    ("loop", json!("loop_one")),
                    ("auto_radio", json!(true)),
                ],
            ),
            (
                json!({"loop": "loop_one"}),
                "[随机：关 shuffle-on.0] [循环：单曲 loop-off.0] [Roon Radio：关 radio-on.0]",
                [
                    ("shuffle", json!(true)),
                    ("loop", json!("disabled")),
                    ("auto_radio", json!(true)),
                ],
            ),
        ];
        for (settings, line, orders) in steps {
            told["settings"] = settings;
            let shown = t.told("Subscribed", json!({"zones": [told]}));
            assert_eq!(shown[5], line);
            t.ordered();
            for (button, (name, to)) in line
                .split(['[', ']'])
                .filter(|b| b.contains('.'))
                .zip(orders)
            {
                let zone = "z1".into();
                let id = button.rsplit(' ').next().unwrap();
                assert_eq!(t.click(id), [Order::Setting { zone, name, to }]);
            }
        }
    }

    fn item(title: &str, key: Option<&str>) -> Item {
        Item {
            title: title.into(),
            subtitle: String::new(),
            key: key.map(Into::into),
            image: None,
            action: false,
            list: true,
        }
    }

    fn page(level: u64, count: usize, items: Vec<Item>) -> Page {
        Page {
            title: format!("L{level}"),
            level,
            count,
            loaded: items.len(),
            items,
        }
    }

    #[test]
    fn what_is_found_is_walked_through_and_left() {
        let mut t = test(None);
        // Nowhere to play it yet.
        t.panel.input("a");
        assert_eq!(t.click("search"), []);
        let playing = json!({"zones": [zone(1, "playing", "A", 30)]});
        let whole = t.told("Subscribed", playing.clone());
        t.ordered();
        let go = |ask, step| Order::Browse {
            output: "o1".into(),
            step,
            ask,
        };
        let heard = |t: &mut Test, ask, heard| {
            t.panel.news(News::Browse { ask, heard });
            drawn()
        };
        assert_eq!(t.click("search"), [go(1, Step::Search("a".into()))]);
        assert_eq!(
            drawn(),
            ["正在搜索…", "[关闭搜索 close]", "[更换 Roon Server leave]"]
        );
        // What is typed into the field counts as well, and a search begun meanwhile is the one that is waited for.
        t.panel.event(Event::Submitted {
            id: "text".into(),
            value: " b ".into(),
        });
        assert_eq!(t.ordered(), [go(2, Step::Search("b".into()))]);
        let list = vec![item("组", None), item("B", Some("kb"))];
        assert_eq!(heard(&mut t, 1, Heard::Done), [""; 0]);
        let shown = heard(&mut t, 2, Heard::Page(page(1, 3, list)));
        assert_eq!(
            shown[..3],
            [
                "「b」的搜索结果",
                "1.0:组//; 1.1:B//",
                "[更多 more.1] [关闭搜索 close]"
            ]
        );
        // What plays goes on behind it.
        assert_eq!(
            t.told(
                "Changed",
                json!({"zones_seek_changed": [{"zone_id": "z1", "seek_position": 9}]})
            ),
            [""; 0]
        );
        let (level, from, ask) = (1, 2, 3);
        assert_eq!(t.click("more.1"), [Order::More { level, from, ask }]);
        assert_eq!(t.click("more.1"), []);
        let mut more = page(1, 3, vec![item("C", Some("kc"))]);
        more.loaded = 3;
        let shown = heard(&mut t, 3, Heard::More(more));
        assert_eq!(
            shown[1..3],
            ["1.0:组//; 1.1:B//; 1.2:C//", "[关闭搜索 close]"]
        );
        assert_eq!(t.row("found", "1.0"), []);
        assert_eq!(t.row("found", "1.9"), []);
        assert_eq!(t.row("found", "1.2"), [go(4, Step::Open("kc".into()))]);
        // One thing at a time.
        assert_eq!(t.row("found", "1.1"), []);
        let shown = heard(&mut t, 4, Heard::Page(page(2, 0, vec![])));
        assert_eq!(
            shown[..3],
            ["L2", "没有找到", "[返回 back.2] [关闭搜索 close]"]
        );
        // A press on the list before.
        assert_eq!(t.row("found", "1.1"), []);
        assert_eq!(t.click("back.2"), [go(5, Step::Back)]);
        let list = vec![item("B", Some("kb2"))];
        heard(&mut t, 5, Heard::Page(page(1, 1, list)));
        // A second press on it comes when the list before is there, which is the first and has no way back.
        assert_eq!(t.click("back.2"), []);
        assert_eq!(t.click("back.3"), []);
        assert_eq!(t.row("found", "3.0"), [go(6, Step::Open("kb2".into()))]);
        let said = |text: &str, error| Heard::Said {
            text: text.into(),
            error,
        };
        t.panel.news(News::Browse {
            ask: 6,
            heard: said("no", true),
        });
        let (text, level) = ("no".into(), Level::Warning);
        assert_eq!(sent()[0].0, FromPlugin::Notify { text, level });
        // Something to do: it is told, and the way leads back, whether the server goes there itself or not.
        let list = |level| {
            let mut now = item("加入队列", Some("q"));
            now.action = true;
            page(level, 2, vec![now, item("D", Some("kd"))])
        };
        let done = || FromPlugin::Notify {
            text: "加入队列：已交给 Roon".into(),
            level: Level::Info,
        };
        assert_eq!(t.row("found", "3.0"), [go(7, Step::Open("kb2".into()))]);
        heard(&mut t, 7, Heard::Page(list(2)));
        assert_eq!(t.row("found", "4.0"), [go(8, Step::Open("q".into()))]);
        sent();
        t.panel.news(News::Browse {
            ask: 8,
            heard: Heard::Done,
        });
        assert_eq!(sent()[0].0, done());
        assert_eq!(t.ordered(), [go(9, Step::Back)]);
        heard(&mut t, 9, Heard::Page(list(1)));
        assert_eq!(t.row("found", "5.0"), [go(10, Step::Open("q".into()))]);
        // Another press meanwhile is none, and is not told as done.
        assert_eq!(t.row("found", "5.1"), []);
        sent();
        t.panel.news(News::Browse {
            ask: 10,
            heard: Heard::Page(list(1)),
        });
        assert_eq!(sent()[0].0, done());
        assert_eq!(t.ordered(), []);
        // Left, the panel is as before; an answer comes too late.
        t.click("close");
        let mut now = drawn();
        now[2] = whole[2].clone();
        assert_eq!(now, whole);
        assert_eq!(heard(&mut t, 10, Heard::Done), [""; 0]);
        // A search that fails leaves nothing open, and neither does a zone that is gone.
        t.click("search");
        assert_eq!(heard(&mut t, 11, Heard::Failed)[0], "A");
        // Nor does one that ends with a word or with nothing.
        for (ask, end) in [(12, said("busy", false)), (13, Heard::Done)] {
            t.click("search");
            assert_eq!(heard(&mut t, ask, end)[0], "A");
        }
        // The rows of a search are not those of the one before. What is done in the first list leaves it open.
        t.click("search");
        let shown = heard(&mut t, 14, Heard::Page(list(1)));
        assert_eq!(shown[1], "7.0:加入队列//; 7.1:D//");
        assert_eq!(t.row("found", "1.0"), []);
        assert_eq!(t.row("found", "7.0"), [go(15, Step::Open("q".into()))]);
        assert_eq!(heard(&mut t, 15, Heard::Done), [""; 0]);
        assert_eq!(t.ordered(), []);
        t.click("search");
        // What was typed into the field is there again when the field is.
        let (id, value) = ("text".into(), "typed".into());
        t.panel.event(Event::Changed { id, value });
        t.told("Changed", json!({"zones_removed": ["z1"]}));
        assert_eq!(t.told("Subscribed", playing)[0], "A");
        let field = t.panel.drawn.as_ref().unwrap().find("text").unwrap();
        assert!(matches!(&field.kind, Kind::TextField { value, .. } if value == "typed"));
    }

    #[test]
    fn a_list_that_became_shorter_is_at_its_end() {
        for (loaded, count, items) in [(1, 1, 0), (1, 3, 0), (2, 2, 1)] {
            let mut t = test(None);
            t.told("Subscribed", json!({"zones": [zone(1, "paused", "A", 30)]}));
            t.panel.input("a");
            t.click("search");
            let heard = Heard::Page(page(1, 3, vec![item("A", None)]));
            t.panel.news(News::Browse { ask: 1, heard });
            assert_eq!(drawn()[2], "[更多 more.1] [关闭搜索 close]");
            t.click("more.1");
            let mut more = page(1, count, vec![item("B", None); items]);
            more.loaded = loaded;
            let heard = Heard::More(more);
            t.panel.news(News::Browse { ask: 2, heard });
            assert_eq!(drawn()[2], "[关闭搜索 close]");
        }
    }

    #[test]
    fn the_slider_sets_the_song_it_was_drawn_for() {
        let mut t = test(None);
        let song = |song: &str, seek: bool| {
            let mut told = zone(1, "playing", song, 30);
            told["is_seek_allowed"] = json!(seek);
            json!({"zones": [told]})
        };
        assert_eq!(
            t.told("Subscribed", song("A", true))[2],
            "<65/200 seek.1> 1:05 / 3:20"
        );
        t.ordered();
        let slide = |t: &mut Test, id: &str, value, done| {
            let id = id.into();
            t.panel.event(Event::Slid { id, value, done });
            t.ordered()
        };
        let to = Order::Seek {
            zone: "z1".into(),
            to: 90,
        };
        assert_eq!(slide(&mut t, "seek.1", 80, false), []);
        assert_eq!(slide(&mut t, "seek.1", 90, true), [to]);
        assert_eq!(
            t.told("Subscribed", song("B", true))[2],
            "<65/200 seek.2> 1:05 / 3:20"
        );
        t.ordered();
        assert_eq!(slide(&mut t, "seek.1", 90, true), []);
        // More is queued, and this goes on.
        let place = |queue: u64, at: u64| {
            let mut told = song("B", true);
            told["zones"][0]["queue_items_remaining"] = json!(queue);
            told["zones"][0]["now_playing"]["seek_position"] = json!(at);
            told
        };
        for (queue, at) in [(2, 65), (3, 66), (3, 20), (2, 21), (3, 21)] {
            t.told("Subscribed", place(queue, at));
            assert_eq!(slide(&mut t, "seek.2", 90, true).len(), 1);
        }
        // The same song once more in the queue.
        assert_eq!(
            t.told("Subscribed", place(1, 0))[2],
            "<0/200 seek.3> 0:00 / 3:20"
        );
        assert_eq!(slide(&mut t, "seek.2", 90, true), []);
        // And another, skipped to before that one had begun.
        t.told("Subscribed", place(0, 0));
        assert_eq!(slide(&mut t, "seek.3", 90, true), []);
        // And back to the one before, once this one has begun.
        t.told("Subscribed", place(0, 5));
        assert_eq!(slide(&mut t, "seek.4", 90, true).len(), 1);
        t.told("Subscribed", place(1, 0));
        assert_eq!(slide(&mut t, "seek.4", 90, true), []);
        assert_eq!(slide(&mut t, "seek.5", 90, true).len(), 1);
        // And once more, with neither begun.
        t.told("Subscribed", place(2, 0));
        assert_eq!(slide(&mut t, "seek.5", 90, true), []);
        // Another one is queued before this one begins, which stays the same.
        let lasting = |queue, left: u64| {
            let mut told = place(queue, 0);
            told["zones"][0]["queue_time_remaining"] = json!(left);
            told
        };
        for (queue, left) in [(2, 400), (3, 580), (5, 780)] {
            t.told("Subscribed", lasting(queue, left));
            assert_eq!(slide(&mut t, "seek.6", 90, true).len(), 1);
        }
        // And back to the same song before it, with neither begun.
        t.told("Subscribed", lasting(6, 980));
        assert_eq!(slide(&mut t, "seek.6", 90, true), []);
        assert_eq!(
            t.told("Subscribed", song("B", false))[2],
            "0.32 1:05 / 3:20"
        );
        assert_eq!(slide(&mut t, "seek.6", 90, true), []);
    }

    #[test]
    fn the_queue_is_shown_and_played_from() {
        let mut t = test(None);
        let mut told = zone(1, "playing", "A", 30);
        told["queue_items_remaining"] = json!(300);
        let whole = t.told("Subscribed", json!({"zones": [told]}));
        t.ordered();
        let queue = |zone: &str, ask| Order::Queue {
            zone: zone.into(),
            ask,
        };
        assert_eq!(t.click("queue"), [queue("z1", 1)]);
        assert_eq!(
            drawn(),
            [
                "播放队列",
                "正在读取…",
                "[返回 close-side]",
                "[更换 Roon Server leave]"
            ]
        );
        let items = json!({"items": [
            {"queue_item_id": 7, "length": 200, "image_key": "ka", "three_line": {"line1": "A", "line2": "歌手", "line3": "专辑"}},
            {"queue_item_id": 9, "length": 61},
        ]});
        let items = || Some(crate::queue::items(&items));
        t.panel.news(News::Queue {
            ask: 9,
            items: items(),
        });
        assert_eq!(drawn(), [""; 0]);
        t.panel.news(News::Queue {
            ask: 1,
            items: items(),
        });
        let shown = drawn();
        assert_eq!(shown[1], "300 首，列出前 2 首。按一首从它开始播放");
        assert_eq!(shown[2], "1.7:A/歌手 · 专辑/正在播放; 1.9:未知曲目//1:01");
        let (key, ask) = ("ka".into(), 1);
        assert_eq!(t.ordered(), [Order::Thumb { key, ask }]);
        let picture = Some(b"a".to_vec());
        t.panel.news(News::Thumb { ask, picture });
        assert!(drawn()[2].starts_with("*1.7:A/"));
        let zone_of = |zone: &str, item| Order::PlayFrom {
            zone: zone.into(),
            item,
        };
        assert_eq!(t.row("queued", "1.9"), [zone_of("z1", 9)]);
        assert_eq!(t.row("queued", "1.8"), []);
        // Grouped anew, the zone is another one, and so is its queue.
        let mut other = zone(5, "playing", "A", 30);
        other["outputs"][0]["output_id"] = json!("o1");
        t.told(
            "Changed",
            json!({"zones_removed": ["z1"], "zones_added": [other]}),
        );
        assert_eq!(t.ordered(), [queue("z5", 2)]);
        t.panel.news(News::Queue {
            ask: 2,
            items: items(),
        });
        t.ordered();
        // Pressed on the queue before, which had an item of that number too.
        assert_eq!(t.row("queued", "1.9"), []);
        assert_eq!(t.row("queued", "2.9"), [zone_of("z5", 9)]);
        assert_eq!(t.click("close-side"), [Order::Unqueue]);
        assert_eq!(drawn()[0], whole[0]);
        // No telling: it is said, and the song is shown again.
        t.click("queue");
        sent();
        t.panel.news(News::Queue {
            ask: 3,
            items: None,
        });
        assert!(matches!(sent()[0].0, FromPlugin::Notify { .. }));
        assert_eq!(t.click("close-side"), []);
        // A search takes its place.
        t.click("queue");
        t.panel.input("a");
        let step = Step::Search("a".into());
        let output = "o1".into();
        assert_eq!(
            t.click("search"),
            [
                Order::Unqueue,
                Order::Browse {
                    output,
                    step,
                    ask: 5
                }
            ]
        );
        assert_eq!(t.click("queue"), [queue("z5", 6)]);
        assert_eq!(drawn()[0], "播放队列");
        // The outputs in its place, pressed before the panel showed the queue.
        assert_eq!(t.click("devices"), [Order::Unqueue]);
        assert_eq!(t.click("queue"), [queue("z5", 7)]);
        // Nothing is left of it with the zone or the server gone.
        t.told("Changed", json!({"zones_removed": ["z5"]}));
        assert_eq!(t.ordered(), [Order::Unqueue]);
        assert_eq!(t.click("devices"), []);
        assert!(t.panel.side.is_none());
    }

    #[test]
    fn outputs_are_grouped_moved_to_and_put_to_sleep() {
        let mut t = test(None);
        let with = |number, state: &str, fits: &[&str]| {
            let mut told = zone(number, state, "A", 30);
            told["outputs"][0]["can_group_with_output_ids"] = json!(fits);
            told
        };
        let mut first = with(1, "playing", &["o1", "o2"]);
        let sources = |status: &str| json!([{"supports_standby": true, "status": status}]);
        first["outputs"][0]["source_controls"] = sources("selected");
        let zones = json!([
            first,
            with(2, "paused", &["o1", "o2"]),
            with(3, "stopped", &[])
        ]);
        t.told("Subscribed", json!({"zones": zones}));
        t.click("devices");
        let shown = drawn();
        let expected = [
            "「区域1」的设备",
            "1:音箱1// [待机 sleep]",
            "加入分组，一起播放同样的音乐",
            "4:音箱2/A/已暂停",
            "把音乐转到别的区域",
            "2:区域2/A/已暂停; 3:区域3/A/已停止",
            "[返回 close-side]",
            "[更换 Roon Server leave]",
        ];
        assert_eq!(shown, expected);
        t.ordered();
        let press = |t: &mut Test, row: &str, button: &str| {
            let (list, row, button) = ("members".into(), row.into(), button.into());
            t.panel.event(Event::RowButton { list, row, button });
            t.ordered()
        };
        let sleep = |on| Order::Sleep {
            output: "o1".into(),
            on,
        };
        assert_eq!(press(&mut t, "1", "sleep"), [sleep(true)]);
        // Not one of this zone's.
        assert_eq!(press(&mut t, "4", "sleep"), []);
        assert_eq!(
            t.row("joinable", "4"),
            [Order::Group(vec!["o1".into(), "o2".into()])]
        );
        assert_eq!(t.row("joinable", "3"), []);
        let transfer = |ask| Order::Transfer {
            from: "o1".into(),
            to: "o3".into(),
            ask,
        };
        assert_eq!(t.row("targets", "3"), [transfer(1)]);
        assert_eq!(t.row("targets", "0"), []);
        // Both in one zone, and the first asleep.
        let mut group = with(4, "playing", &["o1", "o2"]);
        let member = with(2, "paused", &["o1", "o2"])["outputs"][0].clone();
        group["outputs"][0]["output_id"] = json!("o1");
        group["outputs"][0]["source_controls"] = sources("standby");
        group["outputs"].as_array_mut().unwrap().push(member);
        let shown = t.told(
            "Changed",
            json!({"zones_removed": ["z1", "z2"], "zones_added": [group]}),
        );
        assert_eq!(
            shown[1],
            "1:音箱4//待机中 [移出分组 ungroup] [唤醒 wake]; 4:音箱2// [移出分组 ungroup]"
        );
        assert_eq!(press(&mut t, "4", "ungroup"), [Order::Ungroup("o2".into())]);
        assert_eq!(press(&mut t, "1", "wake"), [sleep(false)]);
        assert_eq!(t.row("joinable", "4"), []);
        // Moved: that zone is shown, now and the next time.
        t.panel.news(News::Moved { ask: 1 });
        assert_eq!(t.ordered(), [Order::Keep("o3".into())]);
        assert_eq!(drawn()[3], "区域3 · 已停止");
        // Not when the person searches in the zone that was shown, or chose another one, before it is done.
        t.panel.chosen = Some("o1".into());
        t.click("devices");
        assert_eq!(t.row("targets", "3"), [transfer(2)]);
        t.panel.input("a");
        t.click("search");
        t.panel.news(News::Moved { ask: 2 });
        assert_eq!(t.ordered(), []);
        assert_eq!(t.panel.chosen.as_deref(), Some("o1"));
        t.click("devices");
        assert_eq!(t.row("targets", "3"), [transfer(4)]);
        t.click("close-side");
        t.row("zones", "3");
        t.row("zones", "6");
        t.panel.news(News::Moved { ask: 4 });
        assert_eq!(t.ordered(), []);
        assert_eq!(t.panel.chosen.as_deref(), Some("o1"));
    }

    #[test]
    fn hotkeys_are_set_all_or_none() {
        let mut t = test(None);
        t.told(
            "Subscribed",
            json!({"zones": [zone(1, "playing", "A", 30)]}),
        );
        t.ordered();
        // What there is has to be known first, or saving one would take the others away.
        t.click("keys");
        assert_eq!(drawn()[5], "(保存快捷键)");
        let (id, value) = ("key-play".into(), "ctrl+alt+x".into());
        t.panel.event(Event::Submitted { id, value });
        assert_eq!(t.click("save-keys"), []);
        t.click("close-side");
        t.panel.news(News::Keys {
            keys: Keys::default(),
            taken: vec![],
            kept: None,
        });
        t.click("keys");
        let row = |id: &str, label: &str| format!("{label} field{id}");
        let shown = drawn();
        assert_eq!(shown[0], "全局快捷键");
        assert_eq!(shown[2], row("", "播放 / 暂停"));
        assert_eq!(shown[5], "[保存快捷键 save-keys]");
        let write = |t: &mut Test, id: &str, value: &str| {
            let (id, value) = (id.into(), value.into());
            t.panel.event(Event::Changed { id, value });
            assert_eq!(t.ordered(), []);
        };
        write(&mut t, "key-play", "ctrl alt p");
        write(&mut t, "key-previous", "Ctrl+Alt+P");
        write(&mut t, "key-next", "N");
        assert_eq!(t.click("save-keys"), []);
        let shown = drawn();
        assert_eq!(shown[3], row(" 和上面的重复了", "上一首"));
        assert_eq!(shown[4], row(" 看不懂，要像 Ctrl+Alt+P", "下一首"));
        // Once one is another, what was said may be wrong.
        write(&mut t, "key-previous", " ");
        let shown = drawn();
        assert_eq!(shown[3], row("", "上一首"));
        assert_eq!(shown[4], row("", "下一首"));
        let (id, value) = ("key-next".into(), "ctrl+alt+n".into());
        t.panel.event(Event::Submitted { id, value });
        let keys = Keys {
            play: "Ctrl+Alt+P".into(),
            next: "Ctrl+Alt+N".into(),
            ..Keys::default()
        };
        assert_eq!(t.ordered(), [Order::Keys(keys.clone())]);
        let taken = vec![Press::Next];
        let kept = Some(false);
        t.panel.news(News::Keys {
            keys: keys.clone(),
            taken: taken.clone(),
            kept,
        });
        assert!(sent().iter().any(|m| matches!(
            m.0,
            FromPlugin::Notify {
                level: Level::Warning,
                ..
            }
        )));
        t.panel.drawn = None;
        let kept = Some(true);
        t.panel.news(News::Keys { keys, taken, kept });
        let shown = drawn();
        assert_eq!(shown[2], row(" 已生效", "播放 / 暂停"));
        assert_eq!(shown[3], row("", "上一首"));
        assert_eq!(shown[4], row(" 被别的程序占用了，换一个", "下一首"));
        // What is typed stays when the server goes, and without one they can be taken back.
        write(&mut t, "key-play", "");
        t.panel.news(News::Lost);
        t.click("close-side");
        t.click("keys");
        write(&mut t, "key-play", "");
        t.panel.news(News::Looking);
        write(&mut t, "key-next", "");
        assert_eq!(t.click("save-keys"), [Order::Keys(Keys::default())]);
        assert_eq!(t.click("close-side"), []);
    }

    #[test]
    fn a_page_is_not_mixed_up_with_what_was_there_before() {
        let mut t = test(Some("o1"));
        let mut zones = json!([zone(1, "playing", "A", 30), zone(2, "paused", "B", 30)]);
        zones[0]["queue_items_remaining"] = json!(3);
        t.told("Subscribed", json!({"zones": zones}));
        t.ordered();
        // A press on the zones that were there before the queue.
        t.click("queue");
        t.row("zones", "2");
        assert_eq!(t.panel.chosen.as_deref(), Some("o1"));
        // What is typed when a transfer is done stays.
        t.click("devices");
        let sent_to = t.row("targets", "2");
        let [Order::Transfer { ask, .. }] = sent_to[..] else {
            panic!("{sent_to:?}")
        };
        t.click("keys");
        let typed = |t: &mut Test, id: &str, value: &str| {
            let (id, value) = (id.into(), value.into());
            t.panel.event(Event::Changed { id, value });
        };
        typed(&mut t, "key-play", "Ctrl+Al");
        t.panel.news(News::Moved { ask });
        assert_eq!(t.ordered(), []);
        // Hotkeys that come late are shown where nothing was typed.
        let keys = Keys {
            play: "Ctrl+Alt+P".into(),
            next: "Ctrl+Alt+N".into(),
            ..Keys::default()
        };
        let (taken, kept) = (vec![], None);
        t.panel.news(News::Keys { keys, taken, kept });
        let tree = t.panel.drawn.clone().unwrap();
        let value = |id: &str| match &tree.find(id).unwrap().kind {
            Kind::TextField { value, .. } => value.clone(),
            _ => panic!(),
        };
        assert_eq!([value("key-play"), value("key-next")], ["", "Ctrl+Alt+N"]);
        t.click("save-keys");
        assert!(matches!(&t.panel.side, Some(Side::Keys { wrong, .. }) if wrong.len() == 1));
        // The field to search with comes back as it was.
        t.click("close-side");
        typed(&mut t, "text", "周");
        t.click("keys");
        t.click("close-side");
        let tree = t.panel.drawn.clone().unwrap();
        let Kind::TextField { value, .. } = &tree.find("text").unwrap().kind else {
            panic!()
        };
        assert_eq!(value, "周");
    }

    #[test]
    fn a_hotkey_is_for_the_zone_that_is_shown() {
        let mut t = test(None);
        let by = Instant::now();
        let control = |what| Order::Press {
            zone: "z1".into(),
            what,
            by,
        };
        let press = |t: &Test, press| {
            sent();
            assert!(t.panel.hotkey(press, by));
            let said = sent()
                .iter()
                .any(|m| matches!(m.0, FromPlugin::Notify { .. }));
            (t.ordered(), said)
        };
        // There may be zones in a moment.
        assert!(!t.panel.hotkey(Press::Play, by));
        t.panel.news(News::Lost);
        assert!(!t.panel.hotkey(Press::Play, by));
        let server = "书房".into();
        t.panel.news(News::Waiting { server });
        assert_eq!(press(&t, Press::Play), (vec![], true));
        let mut told = zone(1, "playing", "A", 30);
        t.told("Subscribed", json!({"zones": [told]}));
        t.ordered();
        let done = |what| (vec![control(what)], false);
        assert_eq!(press(&t, Press::Play), done("playpause"));
        assert_eq!(press(&t, Press::Previous), done("previous"));
        assert_eq!(press(&t, Press::Next), (vec![], true));
        // Radio that cannot pause, and nothing to play.
        told["is_pause_allowed"] = json!(false);
        t.told("Subscribed", json!({"zones": [told]}));
        assert_eq!(press(&t, Press::Play), done("stop"));
        (told["state"], told["is_play_allowed"]) = (json!("stopped"), json!(false));
        t.told("Subscribed", json!({"zones": [told]}));
        assert_eq!(press(&t, Press::Play), (vec![], true));
    }

    #[test]
    fn a_long_line_is_cut() {
        let name = "名".repeat(LINE);
        assert_eq!(short(&name), name);
        assert_eq!(short(&format!("{name}字")), format!("{name}…"));
    }

    #[test]
    fn the_cover_comes_when_it_is_there_and_stays_until_the_next() {
        let mut t = test(None);
        t.told(
            "Subscribed",
            json!({"zones": [zone(1, "playing", "A", 30)]}),
        );
        let cover = |song: &str, picture: Option<&[u8]>| News::Cover {
            key: format!("cover of {song}"),
            picture: picture.map(Into::into),
        };
        t.panel.news(cover("A", Some(b"a")));
        let messages = sent();
        assert_eq!(
            messages[0],
            (FromPlugin::Picture { picture: COVER }, b"a".to_vec())
        );
        assert!(matches!(messages[1].0, FromPlugin::Ui { .. }));
        let shown = t.told(
            "Changed",
            json!({"zones_changed": [zone(1, "playing", "B", 30)]}),
        );
        assert_eq!(shown[..2], ["picture", "B"]);
        // The one before comes too late.
        t.panel.news(cover("A", Some(b"a")));
        assert!(sent().is_empty());
        t.panel.news(cover("B", None));
        assert_eq!(drawn()[0], "B");
        assert_eq!(t.ordered().len(), 2);
    }

    #[test]
    fn one_volume_at_a_time_and_never_over_the_limit() {
        let mut t = test(None);
        t.told(
            "Subscribed",
            json!({"zones": [zone(1, "playing", "A", 98)]}),
        );
        t.ordered();
        let to = |ask, to| Order::Volume {
            output: "o1".into(),
            to,
            ask,
        };
        let answer = |ask, done| News::Volume { ask, done };
        assert_eq!(t.click("up.1"), [to(1, 99.0)]);
        // Until the server tells that volume, no other is sent: not for a yes, nor for the song that goes on.
        t.panel.news(answer(1, true));
        t.told(
            "Changed",
            json!({"zones_seek_changed": [{"zone_id": "z1", "seek_position": 66}]}),
        );
        assert_eq!(t.click("up.1"), []);
        // What is shown is what the server says.
        let at = |value| json!({"zones_changed": [zone(1, "playing", "A", value)]});
        let shown = t.told("Changed", at(99));
        assert_eq!(shown[5], "音箱1  99 [− down.1] [+ up.1] [静音 mute.1]");
        assert_eq!(t.ordered(), []);
        assert_eq!(t.click("up.1"), [to(2, 100.0)]);
        let shown = t.told("Changed", at(100));
        assert_eq!(shown[5], "音箱1  100 [− down.1] (+) [静音 mute.1]");
        assert_eq!(t.click("up.1"), []);
        // Somebody else's volume comes while ours is on its way: ours is still to come, and is waited for.
        assert_eq!(t.click("down.1"), [to(3, 99.0)]);
        let shown = t.told("Changed", at(20));
        assert_eq!(shown[5], "音箱1  20 [− down.1] [+ up.1] [静音 mute.1]");
        assert_eq!(t.click("down.1"), []);
        t.told("Changed", at(99));
        assert_eq!(t.click("down.1"), [to(4, 98.0)]);
        // It never comes: not waited for any longer, and its late refusal is not that of the next.
        t.told("Changed", at(20));
        t.panel.aims.get_mut("o1").unwrap().at -= REPORT;
        assert_eq!(t.click("down.1"), [to(5, 19.0)]);
        t.panel.news(answer(4, false));
        assert_eq!(t.click("down.1"), []);
        // Refused: from where it is.
        t.panel.news(answer(5, false));
        assert_eq!(t.click("up.1"), [to(6, 21.0)]);
        // Another connection knows nothing of what was on its way.
        t.panel.news(News::Lost);
        t.told(
            "Subscribed",
            json!({"zones": [zone(1, "playing", "A", 50)]}),
        );
        t.ordered();
        assert_eq!(t.click("up.1"), [to(7, 51.0)]);
        let mute = |on| Order::Mute {
            output: "o1".into(),
            on,
        };
        // Muted once the server says so, and not when it refuses.
        assert_eq!(t.click("mute.1"), [mute(true)]);
        assert_eq!(drawn(), [""; 0]);
        let mut muted = zone(1, "playing", "A", 50);
        muted["outputs"][0]["volume"]["is_muted"] = json!(true);
        let shown = t.told("Changed", json!({"zones_changed": [muted]}));
        assert_eq!(
            shown[5],
            "音箱1  50（已静音） [− down.1] [+ up.1] [恢复 unmute.1]"
        );
        assert_eq!(t.click("unmute.1"), [mute(false)]);
        let mut blind = zone(1, "playing", "A", 50);
        blind["outputs"][0]["volume"] = json!({"type": "incremental"});
        let shown = t.told("Changed", json!({"zones_changed": [blind]}));
        assert_eq!(shown[5], "音箱1 [− down.1] [+ up.1]");
        let nudge = Order::Nudge {
            output: "o1".into(),
            up: true,
        };
        assert_eq!(t.click("up.1"), [nudge]);
    }

    #[test]
    fn with_several_zones_the_person_chooses() {
        let mut t = test(None);
        let zones = json!([zone(1, "paused", "A", 1), zone(2, "stopped", "B", 2)]);
        let shown = t.told("Subscribed", json!({"zones": zones}));
        let expected = [
            "选择播放区域",
            "0:区域1/A/已暂停; 1:区域2/B/已停止",
            "[更换 Roon Server leave]",
        ];
        assert_eq!(shown, expected);
        let ordered = t.row("zones", "1");
        assert_eq!(
            ordered,
            [Order::Keep("o2".into()), Order::Cover("cover of B".into())]
        );
        let shown = drawn();
        assert_eq!(shown[0], "B");
        assert_eq!(
            shown[7..9],
            ["播放区域", "0:区域1/A/已暂停; 1:区域2/B/正在显示"]
        );
        // Grouped: another zone, with both outputs, the volume of each its own.
        let mut group = zone(3, "playing", "B", 2);
        let other = zone(1, "paused", "A", 1)["outputs"][0].clone();
        group["outputs"].as_array_mut().unwrap().insert(0, other);
        group["outputs"][1]["output_id"] = json!("o2");
        let shown = t.told(
            "Changed",
            json!({"zones_removed": ["z1", "z2"], "zones_added": [group]}),
        );
        assert_eq!(shown[3], "区域3 · 正在播放");
        assert!(shown[5].starts_with("音箱1  1 ") && shown[6].starts_with("音箱3  2 "));
        // Gone: no other is taken in its place.
        let shown = t.told(
            "Changed",
            json!({"zones_removed": ["z3"], "zones_added": [zone(1, "playing", "A", 1)]}),
        );
        assert_eq!(shown[0], "选择播放区域");
        assert_eq!(
            t.click("pause.3"),
            [Order::Control {
                zone: "z3".into(),
                what: "pause"
            }]
        );
    }

    #[test]
    fn the_one_that_plays_is_taken_and_stays() {
        let mut t = test(None);
        let zones = json!([zone(1, "paused", "A", 30), zone(2, "playing", "B", 30)]);
        t.told("Subscribed", json!({"zones": zones}));
        // For the hotkeys, not for the next panel.
        let shown = |i: &Input| matches!(i, Input::Order(Order::Shown(o)) if o == "o2");
        assert_eq!(t.orders.try_iter().filter(|i| shown(i)).count(), 1);
        let mut t = test(None);
        let zones = json!([zone(1, "paused", "A", 1), zone(2, "playing", "B", 2)]);
        assert_eq!(t.told("Subscribed", json!({"zones": zones}))[0], "B");
        let now = json!({"zones_changed": [zone(1, "playing", "A", 1), zone(2, "paused", "B", 2)]});
        assert_eq!(t.told("Changed", now)[0], "B");
        // One chosen another day goes first.
        let mut t = test(Some("o1"));
        assert_eq!(t.told("Subscribed", json!({"zones": zones}))[0], "A");
    }

    #[test]
    fn on_the_way_to_a_server_it_says_what_to_do() {
        let mut t = test(None);
        t.panel.draw();
        assert_eq!(drawn(), ["正在连接 Roon Server…"]);
        t.panel.news(News::Found {
            servers: vec![],
            failed: Some("x".into()),
        });
        let shown = drawn();
        assert_eq!(
            (shown[0].as_str(), shown[3].as_str()),
            ("连接不到 x，正在重试…", "field")
        );
        let at = "10.0.0.7:9330".parse().unwrap();
        let server = Server {
            id: "s".into(),
            name: "书房\n".into(),
            at,
        };
        t.panel.news(News::Found {
            servers: vec![server.clone()],
            failed: None,
        });
        assert_eq!(drawn()[1], "0:书房/10.0.0.7/");
        assert_eq!(t.row("servers", "0"), [Order::Choose(server.clone())]);
        assert_eq!(t.row("servers", "1"), []);
        // One that comes to stand before it does not get its row's number, nor one that comes when it is gone.
        let other = Server {
            id: "a".into(),
            name: "A".into(),
            at,
        };
        let found = |servers: &[&Server]| News::Found {
            servers: servers.iter().map(|s| (*s).clone()).collect(),
            failed: None,
        };
        t.panel.news(found(&[&other, &server]));
        assert_eq!(drawn()[1], "1:A/10.0.0.7/; 0:书房/10.0.0.7/");
        assert_eq!(t.row("servers", "0"), [Order::Choose(server.clone())]);
        t.panel.news(found(&[&other]));
        assert_eq!(t.row("servers", "0"), []);
        drawn();
        for (typed, order) in [(" 10.0.0.8 ", Some("10.0.0.8")), ("  ", None)] {
            let (id, value) = ("address".into(), typed.into());
            t.panel.event(Event::Submitted { id, value });
            let order = order.map(|a| Order::Address(a.into()));
            assert_eq!(t.ordered(), Vec::from_iter(order));
        }
        t.panel.news(News::Waiting {
            server: "书房".into(),
        });
        assert_eq!(drawn()[0], "还差一步：在 Roon 里启用");
        t.panel.news(News::Refused("no".into()));
        assert!(drawn()[0].ends_with("：no"));
        t.panel.news(News::Lost);
        assert_eq!(drawn()[1], "[更换 Roon Server leave]");
        assert!(t.told("Subscribed", json!({"zones": []}))[0].starts_with("没有可用的播放区域"));
        t.panel.news(News::Failed);
        assert!(matches!(sent()[0].0, FromPlugin::Notify { .. }));
        t.panel.close();
        t.panel.news(News::Lost);
        t.panel.news(News::Failed);
        t.panel.draw();
        assert!(sent().is_empty());
    }

    #[test]
    #[ignore = "writes the panels of the store's pictures: tools/shots.ps1"]
    fn store_shots() {
        use ft_plugin_run::shots::{sample, Shots};
        const SONGS: [(&str, &str, &str, u32); 6] = [
            ("月光码头", "林夜", "潮汐以后", 254),
            ("潮汐以后", "林夜", "潮汐以后", 231),
            ("橙色海面", "南岸乐队", "日落电台", 198),
            ("绿洲", "陈默 / 弦乐四重奏", "同心圆", 312),
            ("三个形状", "白纸合奏团", "纸上建筑", 276),
            ("末班渡轮", "林夜", "潮汐以后", 243),
        ];
        const COVERS: [&str; 6] = ["1", "1", "2", "3", "4", "1"];
        let Some(mut shots) = Shots::of("roon") else {
            return;
        };
        let cover = |key: &str| sample(&format!("cover-{key}.jpg"));
        let lines = |n: usize| {
            let (song, by, album, _) = SONGS[n];
            json!({"line1": song, "line2": by, "line3": album})
        };
        let mut told = zone(1, "playing", "", 42);
        told["display_name"] = json!("客厅");
        told["is_next_allowed"] = json!(true);
        told["is_seek_allowed"] = json!(true);
        told["queue_items_remaining"] = json!(SONGS.len());
        told["settings"] = json!({"shuffle": false, "loop": "disabled", "auto_radio": true});
        told["outputs"][0]["display_name"] = json!("客厅音箱");
        told["now_playing"] =
            json!({"seek_position": 97, "length": 254, "image_key": "1", "three_line": lines(0)});
        let mut t = test(None);
        // Each cover that was asked for comes at once.
        let mut shoot = |t: &mut Test, name, typed| {
            while let Ok(Input::Order(order)) = t.orders.try_recv() {
                match order {
                    Order::Cover(key) => {
                        let picture = Some(cover(&key));
                        t.panel.news(News::Cover { key, picture });
                    }
                    Order::Thumb { key, ask } => {
                        let picture = Some(cover(&key));
                        t.panel.news(News::Thumb { ask, picture });
                    }
                    _ => {}
                }
            }
            shots.take(sent());
            shots.save(name, typed);
        };
        t.zones.hear("Subscribed", &json!({"zones": [told]}));
        t.panel.news(News::Zones(t.zones.clone()));
        shoot(&mut t, "playing", "");

        t.panel.event(Event::Clicked { id: "queue".into() });
        let queued = |n: usize| json!({"queue_item_id": n, "length": SONGS[n].3, "image_key": COVERS[n], "three_line": lines(n)});
        let queue: Vec<Value> = (0..SONGS.len()).map(queued).collect();
        let items = Some(crate::queue::items(&json!({"items": queue})));
        t.panel.news(News::Queue { ask: 1, items });
        shoot(&mut t, "queue", "");

        t.panel.event(Event::Clicked {
            id: "close-side".into(),
        });
        t.panel.input("潮汐");
        t.panel.event(Event::Clicked {
            id: "search".into(),
        });
        let asks = t.orders.try_iter().filter_map(|i| match i {
            Input::Order(Order::Browse { ask, .. }) => Some(ask),
            _ => None,
        });
        let ask = asks.last().expect("a search");
        let found = |title: &str, subtitle: &str, image: &str| Item {
            subtitle: subtitle.into(),
            image: Some(image.into()),
            ..item(title, Some(title))
        };
        let items = vec![
            found("潮汐以后", "专辑 · 林夜", "1"),
            found("潮汐以后", "歌曲 · 林夜", "1"),
            found("潮汐表", "歌曲 · 南岸乐队", "2"),
            found("在潮汐之间", "专辑 · 陈默", "3"),
            found("潮汐练习曲", "歌曲 · 白纸合奏团", "4"),
        ];
        let heard = Heard::Page(page(1, items.len(), items));
        t.panel.news(News::Browse { ask, heard });
        shoot(&mut t, "search", "潮汐");
    }
}
