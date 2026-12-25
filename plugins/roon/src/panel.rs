//! The panel. A person opens it in the middle of something else, to do one thing and go back: to stop the music, to see
//! what plays, to turn it down, to put something on. So the input box is the only field there is: with nothing in it Enter
//! plays and pauses, with something in it Enter searches. What is done now and then is in the menu of actions and has keys,
//! so that all of the panel is what plays ([`view`]). Before that, it is what is needed to reach a Roon Server.

mod side;
mod view;

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::{Level, PictureId};
use ft_plugin_guest::core::ui::{Event, Tree};
use ft_plugin_guest::Remote;
use serde_json::Value;
use shown_pictures::Pictures;

use crate::browse::{Heard, Page, Step};
use crate::keys::{Combo, Keys, Press};
use crate::link::{Input, News, Order};
use crate::sood::Server;
use crate::thumbs::Thumbs;
use crate::zones::{clean, near, Lines, Playing, Zone, Zones};

use side::Side;
use view::short;

const COVER: PictureId = PictureId(1);
/// Rows of zones and of servers, and outputs of one zone: far more than a house has, and few enough for the host.
const MOST: usize = 100;
/// Rows of what was found. Who has not seen it by then searches for it better.
const MOST_FOUND: usize = 500;
/// How long to wait for the server to tell a volume that was sent. It may never: when the output does not obey, or
/// when somebody else was quicker.
const REPORT: Duration = Duration::from_secs(2);

pub struct Panel {
    remote: Remote,
    orders: Sender<Input>,
    view: View,
    /// An output of the zone that is shown. A zone that is grouped anew is another one, with this output in it.
    chosen: Option<String>,
    /// The cover that was asked for last, and whether one is there to show.
    cover: Option<String>,
    has_cover: bool,
    pictures: Pictures,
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
    /// What is in the input box.
    typed: String,
    /// The panel was opened with that, and there is no zone yet to search from.
    waits: bool,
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
            pictures: Pictures::default(),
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
                    // Hotkeys that are being typed stay.
                    if !matches!(self.side, Some(Side::Keys { .. })) {
                        self.close_side();
                    }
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
                        self.pictures.put(&self.remote, COVER, picture);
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
        }
        self.search_if_waiting();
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
            self.pictures.put(&self.remote, place, bytes);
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
            Event::Clicked { id } | Event::Acted { action: id, .. } => self.clicked(&id),
            // Only as the panel opens with text after the keyword, which mostly is before there is a zone.
            Event::Entered { text } => {
                self.search.typed = clean(&text);
                self.search.waits = true;
            }
            Event::Chosen { id, option } if id == "zone-choice" => self.choose_zone(&option),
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
            Event::RowClicked { list, row } if list == "zones" => self.choose_zone(&row),
            Event::RowClicked { list, row } if list == "servers" => {
                let id = row.parse().ok().and_then(|n: usize| self.names.get(n));
                if let View::Found { servers, .. } = &self.view {
                    if let Some(server) = servers.iter().find(|s| Some(&s.id) == id) {
                        self.order(Order::Choose(server.clone()));
                    }
                }
            }
            _ => {}
        }
        self.search_if_waiting();
        self.want_cover();
        self.draw();
    }

    /// A button, or an action, which has the id of the button that does the same.
    fn clicked(&mut self, id: &str) {
        match id.split_once('.') {
            None => match id {
                "leave" => self.order(Order::Leave),
                "search" => {
                    self.search();
                }
                "close" => self.search.found = None,
                "queue" | "devices" | "keys" => self.open_side(id),
                "save-keys" => self.save_keys(),
                "close-side" => self.close_side(),
                _ => {}
            },
            Some((what @ ("back" | "more"), list)) => self.browse(what, list),
            Some((what, number)) => {
                let name = number.parse().ok().and_then(|n: usize| self.names.get(n));
                if let Some(name) = name.cloned() {
                    self.pressed(what, name);
                }
            }
        }
    }

    /// Another zone, by its number. Not from a page that has none to choose from: it was pressed before that was there.
    fn choose_zone(&mut self, number: &str) {
        let View::Zones(zones) = &self.view else {
            return;
        };
        if self.search.found.is_some() || self.side.is_some() {
            return;
        }
        let zone = number.parse().ok().and_then(|n: usize| self.names.get(n));
        let zone = zones.all.iter().find(|z| Some(&z.id) == zone);
        if let Some(output) = zone.and_then(|z| z.outputs.first()) {
            let output = output.id.clone();
            self.order(Order::Keep(output.clone()));
            self.chosen = Some(output);
            self.moving = None;
        }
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
            "silence" | "unsilence" => return self.silence(&of, button == "silence"),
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

    /// Every output of a zone that can be muted, or be heard again.
    fn silence(&self, zone: &str, on: bool) {
        let View::Zones(zones) = &self.view else {
            return;
        };
        let zone = zones.all.iter().find(|z| z.id == zone);
        for output in zone.iter().flat_map(|z| &z.outputs) {
            if output.volume.as_ref().and_then(|v| v.muted) == Some(!on) {
                let output = output.id.clone();
                self.order(Order::Mute { output, on });
            }
        }
    }

    /// What was typed after the keyword in the input window.
    pub fn input(&mut self, text: &str) {
        let text = clean(text);
        if text != self.search.typed {
            self.search.typed = text;
            self.search.waits = false;
        }
        self.draw();
    }

    /// What the panel was opened with is searched for as soon as there is a zone to play it in.
    /// Not while hotkeys are being typed, which would be gone: then it is once that page is closed.
    fn search_if_waiting(&mut self) {
        let typing = matches!(self.side, Some(Side::Keys { .. }));
        if self.search.waits && !typing && self.shown().is_some() {
            self.search();
        }
    }

    fn search(&mut self) {
        let text = self.search.typed.clone();
        if text.is_empty() || self.shown().is_none() {
            return;
        }
        self.search.waits = false;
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
            self.pictures.show(&self.remote, tree.clone());
            self.drawn = Some(tree);
        }
    }
}

impl Found {
    /// Whether there is a way back to another list of this search.
    fn deeper(&self) -> bool {
        self.page.as_ref().is_some_and(|p| p.level > self.top)
    }
}

/// What an action that changes a zone's settings is for the server.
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

#[cfg(test)]
mod tests {
    use super::view::LINE;
    use super::*;
    use crate::browse::Item;
    use crate::core::zone;
    use ft_plugin_guest::core::protocol::FromPlugin;
    use ft_plugin_guest::core::ui::{Action, Kind, ListRow, Node, RowButton};
    use ft_plugin_guest::{sent, Host};
    use serde_json::json;
    use shown_pictures::Screen;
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

        fn act(&mut self, action: &str) -> Vec<Order> {
            let (id, action) = ("actions".into(), action.into());
            self.panel.event(Event::Acted { id, action });
            self.ordered()
        }

        fn row(&mut self, list: &str, row: &str) -> Vec<Order> {
            self.panel.event(Event::RowClicked {
                list: list.into(),
                row: row.into(),
            });
            self.ordered()
        }

        /// The menu of actions of the last tree, the first of which is what Enter does: what each does, and in brackets
        /// one that cannot be done now.
        fn actions(&self) -> Vec<(String, String)> {
            let tree = self.panel.drawn.as_ref().unwrap();
            let Kind::Actions { actions } = &tree.find("actions").unwrap().kind else {
                panic!()
            };
            let action = |a: &Action| match a.enabled {
                true => (a.id.clone(), a.label.clone()),
                false => (a.id.clone(), format!("({})", a.label)),
            };
            actions.iter().map(action).collect()
        }

        fn enter(&self) -> String {
            self.actions().swap_remove(0).1
        }

        fn has(&self, id: &str) -> bool {
            self.actions().iter().any(|a| a.0 == id)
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
        // The menu has its own look, and the last line is there with every zone.
        let own = |n: &&Node| n.id != "actions" && n.id != "how";
        children.iter().filter(own).map(said).collect()
    }

    fn said(node: &Node) -> String {
        match &node.kind {
            Kind::Row { children } => children.iter().map(said).collect::<Vec<_>>().join(" "),
            Kind::Text { text, .. } => text.clone(),
            Kind::Button { label, enabled, .. } if *enabled => format!("[{label} {}]", node.id),
            Kind::Button { label, .. } => format!("({label})"),
            Kind::Progress { value: Some(value) } => format!("{value:.2}"),
            Kind::Progress { value: None } => "…".into(),
            Kind::Picture { .. } => "picture".into(),
            Kind::TextField { .. } => "field".into(),
            Kind::Choice {
                options,
                chosen,
                arrows,
                ..
            } => {
                let arrows = if *arrows { "←→ " } else { "" };
                format!("{arrows}{}", choice(options, chosen))
            }
            Kind::Select {
                options, chosen, ..
            } => format!("select {}", choice(options, chosen)),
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

    fn choice(options: &[RowButton], chosen: &str) -> String {
        let option = |o: &RowButton| match o.id == chosen {
            true => format!("<{} {}>", o.label, o.id),
            false => format!("{} {}", o.label, o.id),
        };
        options.iter().map(option).collect::<Vec<_>>().join(" | ")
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
            "0.32",
            "[上一首 previous.0] [暂停 pause.0] (下一首) 1:05 / 3:20 · 区域1 [播放队列 queue]",
            "音箱1  30 0.30 [− down.1] [+ up.1] [静音 mute.1]",
        ];
        assert_eq!(shown, expected);
        let expected = [
            ("pause.0", "暂停"),
            ("previous.0", "上一首"),
            ("next.0", "(下一首)"),
            ("silence.0", "静音"),
            ("queue", "播放队列"),
            ("devices", "设备与分组"),
            ("keys", "全局快捷键"),
            ("leave", "更换 Roon Server"),
        ];
        assert_eq!(
            t.actions(),
            expected.map(|(id, label)| (id.to_string(), label.to_string()))
        );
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
            "(上一首) [停止 stop.0] (下一首) R [播放队列 queue]",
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
                "",
                [
                    ("shuffle-on.0", "随机播放", "shuffle", json!(true)),
                    ("loop-all.0", "循环播放全部", "loop", json!("loop")),
                    ("radio-off.0", "关闭 Roon Radio", "auto_radio", json!(false)),
                ],
            ),
            (
                json!({"shuffle": true, "loop": "loop", "auto_radio": false}),
                " · 随机 · 循环全部",
                [
                    ("shuffle-off.0", "关闭随机播放", "shuffle", json!(false)),
                    ("loop-one.0", "只循环这一首", "loop", json!("loop_one")),
                    ("radio-on.0", "打开 Roon Radio", "auto_radio", json!(true)),
                ],
            ),
            (
                json!({"loop": "loop_one"}),
                " · 单曲循环",
                [
                    ("shuffle-on.0", "随机播放", "shuffle", json!(true)),
                    ("loop-off.0", "关闭循环", "loop", json!("disabled")),
                    ("radio-on.0", "打开 Roon Radio", "auto_radio", json!(true)),
                ],
            ),
        ];
        for (settings, said, orders) in steps {
            told["settings"] = settings;
            let shown = t.told("Subscribed", json!({"zones": [told]}));
            let about = format!(" 1:05 / 3:20 · 区域1{said} [");
            assert!(shown[3].contains(&about), "{}", shown[3]);
            t.ordered();
            for (id, label, name, to) in orders {
                assert!(t.actions().contains(&(id.into(), label.into())));
                let zone = "z1".into();
                let done = [Order::Setting { zone, name, to }];
                assert_eq!(t.act(id), done);
                assert_eq!(t.click(id), done);
            }
        }
    }

    #[test]
    fn enter_plays_or_searches_and_never_leaves_what_is_there() {
        let mut t = test(None);
        t.panel.draw();
        assert_eq!(t.enter(), "(正在连接…)");
        assert!(!t.has("leave"));
        t.panel.news(News::Lost);
        assert_eq!(t.enter(), "(正在重连…)");
        let server = "书房".into();
        t.panel.news(News::Waiting { server });
        assert_eq!(t.enter(), "(正在等待启用…)");
        t.told("Subscribed", json!({"zones": []}));
        assert_eq!(t.enter(), "(没有播放区域)");
        let two = json!([zone(1, "paused", "A", 1), zone(2, "paused", "B", 2)]);
        t.told("Subscribed", json!({"zones": two}));
        assert_eq!(t.enter(), "(先选播放区域)");
        let play = |state: &str, pause: bool, play: bool| {
            let mut told = zone(1, state, "A", 30);
            told["is_pause_allowed"] = json!(pause);
            told["is_play_allowed"] = json!(play);
            json!({"zones": [told]})
        };
        let mut t = test(None);
        for (state, pause, may, first) in [
            ("playing", true, false, "暂停"),
            ("playing", false, false, "停止"),
            ("paused", false, true, "播放"),
            ("stopped", false, false, "(播放)"),
        ] {
            t.told("Subscribed", play(state, pause, may));
            assert_eq!(t.enter(), first);
        }
        // With a word in the box it searches, from every page of the zone.
        t.told("Subscribed", play("playing", true, false));
        t.panel.input("  一二三四五六七八九十一二三 ");
        assert_eq!(t.enter(), "搜索「一二三四五六七八九十一二…」");
        t.panel.input("周");
        for page in ["queue", "devices"] {
            t.click(page);
            assert_eq!(t.enter(), "搜索「周」");
            assert!(!t.has(page), "it is there already");
        }
        t.click("keys");
        assert_eq!(t.enter(), "(保存快捷键)");
        t.click("close-side");
        t.act("search");
        assert_eq!(t.enter(), "(正在搜索…)");
        let list = vec![item("B", Some("kb"))];
        let heard = Heard::Page(page(1, 1, list));
        t.panel.news(News::Browse { ask: 2, heard });
        // Enter once more, on the same word, leaves what it found.
        assert_eq!(t.enter(), "重新搜索");
        t.panel.input("林");
        assert_eq!(t.enter(), "搜索「林」");
        t.panel.input("");
        assert_eq!(t.enter(), "返回播放");
    }

    #[test]
    fn what_the_panel_is_opened_with_is_searched_for_once_there_is_a_zone() {
        let entered = |t: &mut Test, text: &str| {
            t.panel.input(text);
            t.panel.event(Event::Entered { text: text.into() });
        };
        let search = |output: &str, text: &str| Order::Browse {
            output: output.into(),
            step: Step::Search(text.into()),
            ask: 1,
        };
        let one = json!({"zones": [zone(1, "playing", "A", 30)]});
        let mut t = test(None);
        entered(&mut t, " 周 ");
        assert_eq!(t.ordered(), []);
        assert_eq!(
            t.told("Subscribed", one.clone())[0],
            "正在搜索「周」… [返回播放 close]"
        );
        assert_eq!(t.ordered()[0], search("o1", "周"));
        // Once.
        t.click("close");
        t.ordered();
        t.told("Subscribed", one.clone());
        assert_eq!(t.ordered(), []);
        // Not when it was taken back in the meantime.
        let mut t = test(None);
        entered(&mut t, "周");
        t.panel.input("");
        t.told("Subscribed", one.clone());
        assert!(t.panel.search.found.is_none());
        // With several zones, in the one that is chosen then.
        let mut t = test(None);
        entered(&mut t, "周");
        let two = json!([zone(1, "paused", "A", 1), zone(2, "paused", "B", 2)]);
        assert_eq!(
            t.told("Subscribed", json!({"zones": two}))[0],
            "选择播放区域"
        );
        let ordered = t.row("zones", "1");
        assert_eq!(ordered[..2], [Order::Keep("o2".into()), search("o2", "周")]);
        // There is one already.
        let mut t = test(None);
        t.told("Subscribed", one);
        t.ordered();
        entered(&mut t, "周");
        assert_eq!(t.ordered(), [search("o1", "周")]);
        // What is typed for the hotkeys meanwhile is not lost: it is searched for after that.
        let mut t = test(None);
        entered(&mut t, "周");
        t.click("keys");
        let one = json!({"zones": [zone(1, "playing", "A", 30)]});
        t.told("Subscribed", one);
        assert!(matches!(t.panel.side, Some(Side::Keys { .. })));
        assert!(t.panel.search.found.is_none());
        t.ordered();
        assert_eq!(t.click("close-side"), [search("o1", "周")]);
    }

    #[test]
    fn all_the_outputs_of_a_zone_are_muted_and_heard_again() {
        let mut t = test(None);
        let mut told = zone(1, "playing", "A", 30);
        let mut other = zone(2, "playing", "A", 30)["outputs"][0].clone();
        other["volume"]["is_muted"] = json!(true);
        let mut fixed = other.clone();
        (fixed["output_id"], fixed["volume"]) = (json!("o3"), Value::Null);
        let outputs = told["outputs"].as_array_mut().unwrap();
        outputs.extend([other, fixed]);
        t.told("Subscribed", json!({"zones": [told]}));
        t.ordered();
        let mute = |output: &str, on| Order::Mute {
            output: output.into(),
            on,
        };
        // Only those that are not yet as they are to be.
        assert!(t.has("silence.0") && !t.has("unsilence.0"));
        assert_eq!(t.act("silence.0"), [mute("o1", true)]);
        told["outputs"][0]["volume"]["is_muted"] = json!(true);
        t.told("Subscribed", json!({"zones": [told]}));
        assert!(t.has("unsilence.0") && !t.has("silence.0"));
        let both = [mute("o1", false), mute("o2", false)];
        assert_eq!(t.act("unsilence.0"), both);
    }

    #[test]
    fn a_volume_is_shown_within_its_limits() {
        let mut t = test(None);
        let mut at = |volume: Value| {
            let mut told = zone(1, "playing", "A", 30);
            told["outputs"][0]["volume"] = volume;
            t.told("Subscribed", json!({"zones": [told]}))[4].clone()
        };
        let shown = at(json!({"type": "db", "min": -80, "max": 0, "value": -40, "step": 1}));
        assert!(shown.contains(" 0.50 "), "{shown}");
        let limited = json!({"type": "number", "min": 0, "max": 100, "value": 30, "step": 1, "soft_limit": 60});
        let shown = at(limited);
        assert!(shown.contains(" 0.50 "), "{shown}");
        // Over it already, and with nothing between the ends.
        let over = json!({"type": "number", "min": 0, "max": 100, "value": 90, "step": 1, "soft_limit": 60});
        assert!(at(over).contains(" 1.00 "));
        let none = json!({"type": "number", "min": 5, "max": 5, "value": 5, "step": 1});
        assert!(!at(none).contains("0."));
    }

    #[test]
    fn a_song_of_no_length_has_no_slider() {
        for (length, at, expected) in [
            (json!(0.4), 0.0, "0.00"),
            (json!(200), 500.0, "<200/200 seek.1>"),
            (json!(0), 3.0, "(上一首)"),
            (Value::Null, 3.0, "(上一首)"),
        ] {
            let mut t = test(None);
            let mut told = zone(1, "playing", "A", 30);
            told["is_seek_allowed"] = json!(true);
            told["is_previous_allowed"] = json!(false);
            told["now_playing"]["length"] = length;
            told["now_playing"]["seek_position"] = json!(at);
            let shown = t.told("Subscribed", json!({"zones": [told]}));
            assert!(shown[2].starts_with(expected), "{shown:?}");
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
        assert_eq!(drawn(), ["正在搜索「a」… [返回播放 close]", "…"]);
        // A search begun meanwhile is the one that is waited for.
        t.panel.input(" b ");
        assert_eq!(t.act("search"), [go(2, Step::Search("b".into()))]);
        sent();
        let list = vec![item("组", None), item("B", Some("kb"))];
        assert_eq!(heard(&mut t, 1, Heard::Done), [""; 0]);
        let shown = heard(&mut t, 2, Heard::Page(page(1, 3, list)));
        assert_eq!(
            shown,
            [
                "「b」的搜索结果 [更多 more.1] [返回播放 close]",
                "1.0:组//; 1.1:B//",
            ]
        );
        assert!(t.has("more.1") && !t.has("back.1"));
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
            shown,
            [
                "「b」的搜索结果 [返回播放 close]",
                "1.0:组//; 1.1:B//; 1.2:C//"
            ]
        );
        assert_eq!(t.row("found", "1.0"), []);
        assert_eq!(t.row("found", "1.9"), []);
        assert_eq!(t.row("found", "1.2"), [go(4, Step::Open("kc".into()))]);
        // One thing at a time.
        assert_eq!(t.row("found", "1.1"), []);
        let shown = heard(&mut t, 4, Heard::Page(page(2, 0, vec![])));
        assert_eq!(
            shown,
            ["L2 [返回上一层 back.2] [返回播放 close]", "没有找到"]
        );
        assert_eq!(t.enter(), "返回上一层");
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
        sent();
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
        let now = drawn();
        assert_eq!((now.len(), &now[..2]), (whole.len(), &whole[..2]));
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
        assert_eq!(heard(&mut t, 15, Heard::Done), shown);
        assert_eq!(t.ordered(), []);
        // A zone that is gone takes it along.
        t.told("Changed", json!({"zones_removed": ["z1"]}));
        assert_eq!(t.told("Subscribed", playing)[0], "A");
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
            assert!(drawn()[0].ends_with(" [更多 more.1] [返回播放 close]"));
            t.click("more.1");
            let mut more = page(1, count, vec![item("B", None); items]);
            more.loaded = loaded;
            let heard = Heard::More(more);
            t.panel.news(News::Browse { ask: 2, heard });
            assert!(drawn()[0].ends_with("结果 [返回播放 close]"));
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
        assert_eq!(t.told("Subscribed", song("A", true))[2], "<65/200 seek.1>");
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
        assert_eq!(t.told("Subscribed", song("B", true))[2], "<65/200 seek.2>");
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
        assert_eq!(t.told("Subscribed", place(1, 0))[2], "<0/200 seek.3>");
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
        assert_eq!(t.told("Subscribed", song("B", false))[2], "0.32");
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
        assert!(whole[3].ends_with("[播放队列（还有 299 首） queue]"));
        assert_eq!(drawn(), ["播放队列 [返回播放 close-side]", "正在读取…"]);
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
        assert!(drawn()[0].starts_with("播放队列 "));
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
            "「区域1」的设备 [返回播放 close-side]",
            "1:音箱1// [待机 sleep]",
            "加入分组，一起播放同样的音乐",
            "4:音箱2/A/已暂停",
            "把音乐转到别的区域",
            "2:区域2/A/已暂停; 3:区域3/A/已停止",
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
        assert!(drawn()[3].contains(" · 区域3 · 已停止 "));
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
        t.row("zones", "5");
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
        assert_eq!(drawn()[0], "全局快捷键 (保存快捷键) [返回 close-side]");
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
        assert_eq!(
            shown[0],
            "全局快捷键 [保存快捷键 save-keys] [返回 close-side]"
        );
        assert_eq!(shown[2], row("", "播放 / 暂停"));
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
    fn the_cover_is_there_again_after_another_page() {
        let mut t = test(None);
        let mut screen = Screen::default();
        let playing = json!({"zones": [zone(1, "playing", "A", 30)]});
        t.zones.hear("Subscribed", &playing);
        t.panel.news(News::Zones(t.zones.clone()));
        let (key, picture) = ("cover of A".into(), Some(b"a".to_vec()));
        t.panel.news(News::Cover { key, picture });
        for page in ["queue", "devices", "keys"] {
            t.click(page);
            t.click("close-side");
            screen.take(&sent());
            let cover = Some(&b"a"[..]);
            assert_eq!(screen.pictures().collect::<Vec<_>>(), [(COVER.0, cover)]);
        }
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
        assert_eq!(shown[4], "音箱1  99 0.99 [− down.1] [+ up.1] [静音 mute.1]");
        assert_eq!(t.ordered(), []);
        assert_eq!(t.click("up.1"), [to(2, 100.0)]);
        let shown = t.told("Changed", at(100));
        assert_eq!(shown[4], "音箱1  100 1.00 [− down.1] (+) [静音 mute.1]");
        assert_eq!(t.click("up.1"), []);
        // Somebody else's volume comes while ours is on its way: ours is still to come, and is waited for.
        assert_eq!(t.click("down.1"), [to(3, 99.0)]);
        let shown = t.told("Changed", at(20));
        assert_eq!(shown[4], "音箱1  20 0.20 [− down.1] [+ up.1] [静音 mute.1]");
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
            shown[4],
            "音箱1  50（已静音） 0.50 [− down.1] [+ up.1] [取消静音 unmute.1]"
        );
        assert_eq!(t.click("unmute.1"), [mute(false)]);
        let mut blind = zone(1, "playing", "A", 50);
        blind["outputs"][0]["volume"] = json!({"type": "incremental"});
        let shown = t.told("Changed", json!({"zones_changed": [blind]}));
        assert_eq!(shown[4], "音箱1 [− down.1] [+ up.1]");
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
        let expected = ["选择播放区域", "0:区域1/A/已暂停; 1:区域2/B/已停止"];
        assert_eq!(shown, expected);
        let ordered = t.row("zones", "1");
        assert_eq!(
            ordered,
            [Order::Keep("o2".into()), Order::Cover("cover of B".into())]
        );
        let shown = drawn();
        assert_eq!(shown[0], "B");
        assert_eq!(shown[5], "←→ 区域1 0 | <区域2 1>");
        // The arrows go through what is in the box, once there is something.
        t.panel.input("b");
        assert_eq!(drawn()[5], "区域1 0 | <区域2 1>");
        t.panel.input("");
        let chosen = |t: &mut Test, option: &str| {
            let (id, option) = ("zone-choice".into(), option.into());
            t.panel.event(Event::Chosen { id, option });
            t.ordered()
        };
        assert_eq!(chosen(&mut t, "0")[0], Order::Keep("o1".into()));
        assert_eq!(chosen(&mut t, "1")[0], Order::Keep("o2".into()));
        assert_eq!(chosen(&mut t, "9"), []);
        // Grouped: another zone, with both outputs, the volume of each its own.
        let mut group = zone(3, "playing", "B", 2);
        let other = zone(1, "paused", "A", 1)["outputs"][0].clone();
        group["outputs"].as_array_mut().unwrap().insert(0, other);
        group["outputs"][1]["output_id"] = json!("o2");
        let shown = t.told(
            "Changed",
            json!({"zones_removed": ["z1", "z2"], "zones_added": [group]}),
        );
        assert!(shown[3].contains(" · 区域3 ["));
        assert!(shown[4].starts_with("音箱1  1 ") && shown[5].starts_with("音箱3  2 "));
        // Gone: no other is taken in its place.
        let shown = t.told(
            "Changed",
            json!({"zones_removed": ["z3"], "zones_added": [zone(1, "playing", "A", 1)]}),
        );
        assert_eq!(shown[0], "选择播放区域");
        assert_eq!(
            t.click("pause.4"),
            [Order::Control {
                zone: "z3".into(),
                what: "pause"
            }]
        );
    }

    #[test]
    fn many_zones_are_in_a_list_that_opens() {
        let mut t = test(Some("o3"));
        let mut zones: Vec<Value> = (1..=5).map(|n| zone(n, "paused", "A", 1)).collect();
        zones[1]["state"] = json!("playing");
        let shown = t.told("Subscribed", json!({"zones": zones}));
        assert_eq!(
            shown[5],
            "select 区域1 2 | 区域2（播放中） 3 | <区域3 0> | 区域4 4 | 区域5 5"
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
        assert_eq!(drawn(), ["正在连接 Roon Server…", "…"]);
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
        assert_eq!(drawn()[2], "[更换 Roon Server leave]");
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
