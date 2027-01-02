//! What there is to show of the server, and what the person can ask of it: what plays in the zone that is shown, its queue,
//! its outputs. The window draws it, and a hotkey does what it is for.

mod air;

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lang::Text;
use serde_json::Value;

use crate::air::Far;
use crate::cast::Screens;
use crate::finder::Told;
use crate::here;
use crate::kept::{Look, Source};
use crate::keys::{Keys, Press};
use crate::link::{Input, News, Order, Side};
use crate::lyrics::sheet::Sheet;
use crate::lyrics::translate::Asked;
use crate::lyrics::{Sites, Song as Sung, Words};
use crate::phrase::Phrase;
use crate::queue::Queued;
use crate::sood::Server;
use crate::stage::Nest;
use crate::tube::{Linking, Standing};
use crate::zones::{near, Lines, Output, Playing, Volume, Zone, Zones};
use crate::Bell;
pub use air::Silent;

/// How long to wait for the server to tell a volume that was sent. It may never: when the output does not obey, or when
/// somebody else was quicker.
const REPORT: Duration = Duration::from_secs(2);
/// While a volume is held and moved it is sent this often at the most, and not before the last one was answered.
const PACE: Duration = Duration::from_millis(50);

pub struct Player {
    orders: Sender<Input>,
    bell: Bell,
    view: View,
    /// An output of the zone that is shown. A zone that is grouped anew is another one, with this output in it.
    chosen: Option<String>,
    /// The volume on its way to each output. It is what is shown until it is there, and what the next step is counted from.
    aims: BTreeMap<String, Aim>,
    held: Option<Held>,
    asks: u64,
    /// The transfer that is on its way, and the output to show once it is done. None when the person went on to
    /// something else in the meantime.
    moving: Option<(u64, String)>,
    /// The last answer to that, and whether it is so.
    moved: Option<(u64, bool)>,
    queue: Option<Queue>,
    /// The hotkeys, and those of them that another program has. None until they are told.
    keys: Option<(Keys, Vec<Press>)>,
    /// How often they were set and it was not told yet what became of it.
    sets: usize,
    look: Look,
    source: Source,
    externals: Vec<crate::ext::SourceSummary>,
    ext_active: Option<String>,
    tube: Standing,
    /// The page to sign in with that was asked for, until it is heard of.
    page: Option<u64>,
    here: Option<here::Standing>,
    /// The song that is shown, with its zone, and how many there were: the bar of one is not the next one's.
    song: (Option<Song>, u64),
    /// The last seek bar published to FinalTools, which sends a position without a song ID.
    pub(crate) strip_song: Option<u64>,
    /// The lists that a song can go to are asked for in the strip: the number that was asked with before, and until when they
    /// are shown.
    pub(crate) strip_saves: Option<(u64, Instant)>,
    /// How many are to be played, how far this one is, and how long all take. With another number, and from the start
    /// again, it is the same song after it or before it.
    place: (u64, f64, Option<f64>),
    /// Covers that came and were not taken yet.
    pictures: Vec<Picture>,
    /// How often the server was lost. What was asked for before does not come.
    losses: u64,
    told: Vec<Told>,
    /// The window is open, which takes the pictures and what there is to say.
    pub watched: bool,
    /// The cover for the strip over FinalTools' input box, while there is to be one.
    cover: Option<Cover>,
    /// And the one for a TV, while there is one that shows what plays.
    poster: Option<Cover>,
    /// How many were asked for, for all the TVs before.
    posters: u64,
    /// The TVs, and the one that is to show it.
    screens: Screens,
    /// The way of the sound there, and how far it is with that.
    far: Arc<Far>,
    air: air::Air,
    /// The words of this song, as [`crate::lyrics::follow`] found them.
    words: Option<(Sung, Words)>,
    /// What the person wants to be told the meaning of, how that goes, and whether it is still to be asked for.
    asked: Option<(Sung, Asked, bool)>,
    closed: bool,
    /// FinalTools has a page for the settings, so that the menus have none.
    pub apart: bool,
}

/// The requests for the strip's covers begin here, and those for the TV's: the window counts its own from 1.
const COVERS: u64 = 1 << 63;
const POSTERS: u64 = COVERS | 1 << 62;

#[derive(Default)]
struct Cover {
    /// The one that is there, until the next is.
    here: Option<Arc<Vec<u8>>>,
    /// Of what plays, and the number it was asked for with while it is waited for.
    key: Option<String>,
    ask: Option<u64>,
    asks: u64,
}

impl Cover {
    /// It is to be the one of `key`, which is asked for with a number from `first` on, once.
    fn follow(&mut self, live: bool, key: &Option<String>, first: u64) -> Option<(u64, String)> {
        if !live {
            // What was on its way does not come.
            if self.ask.take().is_some() {
                self.key = None;
                self.here = None;
            }
            return None;
        }
        if self.key == *key {
            return None;
        }
        (self.key, self.ask) = (key.clone(), None);
        let Some(key) = key else {
            self.here = None;
            return None;
        };
        let ask = first + self.asks;
        (self.asks, self.ask) = (self.asks + 1, Some(ask));
        Some((ask, key.clone()))
    }

    /// It came, or there is none.
    fn came(&mut self, ask: u64, picture: Option<Vec<u8>>) {
        if self.ask == Some(ask) {
            (self.ask, self.here) = (None, picture.map(Arc::new));
        }
    }
}

type Song = (String, Lines, Option<f64>);
/// With the number it was asked for with.
pub type Picture = (String, Side, u64, Option<Vec<u8>>);

/// Where the person wants a volume. [`Player::view`] has it already.
struct Aim {
    to: f64,
    /// What the server says it is meanwhile, which is shown again when it does not get there.
    told: f64,
    sent: Option<Sent>,
}

struct Sent {
    ask: u64,
    to: f64,
    at: Instant,
    /// The server took it.
    taken: bool,
}

impl Aim {
    /// It is there, and nothing that was sent before takes it away again. Until the server took the last one, it may tell a
    /// volume from before that happens to be the same.
    fn arrived(&self) -> bool {
        let last = |s: &Sent| s.taken && near(s.to, self.to);
        near(self.told, self.to) && self.sent.as_ref().is_some_and(last)
    }
}

/// The volume the person holds.
struct Held {
    /// The zone it is in, unless that is the one that is shown.
    zone: Option<String>,
    output: String,
}

/// What the shown zone plays next.
#[derive(Clone)]
pub struct Queue {
    pub ask: u64,
    pub zone: String,
    pub items: Items,
}

#[derive(Clone)]
pub enum Items {
    Waited,
    Told(Arc<Vec<Queued>>),
    /// The server does not tell them.
    None,
}

#[derive(Clone, Debug, PartialEq)]
pub enum View {
    Looking,
    Found {
        servers: Vec<Server>,
        failed: Option<String>,
    },
    Waiting(String),
    Refused(String),
    /// The zones as they were last.
    Lost(Zones),
    Zones(Zones),
}

impl View {
    /// As they are, or as they were before the connection broke.
    pub fn zones(&self) -> Option<&Zones> {
        match self {
            View::Zones(zones) | View::Lost(zones) => Some(zones),
            _ => None,
        }
    }
}

impl Player {
    pub fn new(orders: Sender<Input>, bell: Bell) -> Player {
        Player {
            orders,
            bell,
            view: View::Looking,
            chosen: None,
            aims: BTreeMap::new(),
            held: None,
            asks: 0,
            moving: None,
            moved: None,
            queue: None,
            keys: None,
            sets: 0,
            look: Look::default(),
            source: Source::default(),
            externals: Vec::new(),
            ext_active: None,
            tube: Standing::default(),
            page: None,
            here: None,
            song: (None, 0),
            strip_song: None,
            strip_saves: None,
            place: (0, 0.0, None),
            pictures: Vec::new(),
            losses: 0,
            told: Vec::new(),
            watched: false,
            cover: None,
            poster: None,
            posters: 0,
            screens: Screens::default(),
            far: Arc::default(),
            air: air::Air::default(),
            words: None,
            asked: None,
            closed: false,
            apart: false,
        }
    }

    /// The output that was chosen before. Told ahead of any zones.
    pub fn choose(&mut self, output: Option<String>) {
        self.chosen = output;
    }

    /// The source from the time before.
    pub fn from(&mut self, source: Source) {
        self.source = source;
    }

    pub fn source(&self) -> Source {
        self.source
    }

    /// Discovered local external music sources.
    pub fn externals(&self) -> &[crate::ext::SourceSummary] {
        &self.externals
    }

    /// The currently selected external source ID, if any.
    pub fn ext_active(&self) -> Option<&str> {
        self.ext_active.as_deref()
    }

    /// Summary of the currently selected external source, if any.
    pub fn current_ext(&self) -> Option<&crate::ext::SourceSummary> {
        let active = self.ext_active.as_deref();
        active
            .and_then(|id| self.externals.iter().find(|s| s.id == id))
            .or_else(|| self.externals.first())
    }

    /// Switch to the external source with this folder ID.
    pub fn switch_ext(&mut self, id: String) {
        if self.source != Source::External || self.ext_active.as_deref() != Some(id.as_str()) {
            self.order(Order::ExtSource(id));
        }
    }

    /// How things are with YouTube, while that is the source.
    pub fn tube(&self) -> Option<Standing> {
        (self.source == Source::YouTube).then(|| self.tube.clone())
    }

    /// How it is with this computer as one of Roon's speakers, if it is to be one.
    pub fn here(&self) -> Option<here::Standing> {
        self.here
    }

    /// This computer is to be a speaker, or not. That is so from here on.
    pub fn speak_here(&mut self, on: bool) {
        self.here = on.then_some(here::Standing::Asks);
        self.order(Order::Here(on));
    }

    /// It is this computer that has something to play, which is not to end with the window.
    pub fn plays_here(&self) -> bool {
        matches!(self.source, Source::YouTube | Source::External)
            && self.live().is_some_and(|z| z.playing.is_some())
    }

    /// The music is to come from there.
    pub fn switch(&mut self, source: Source) {
        if self.source != source {
            self.order(Order::Source(source));
        }
    }

    /// The window to sign in with is to open. That it does is known from here on: the one with this may close at once. A page in
    /// the panel is asked for also while the one before is on its way out.
    pub fn sign_in(&mut self, nest: Option<Nest>) {
        if !std::mem::replace(&mut self.tube.signing, true) || nest.is_some() {
            self.page = nest.map(|n| n.ask);
            self.order(Order::SignIn(nest));
        }
    }

    /// How things are there now. What was told before the page was asked for does not know of it yet.
    fn stands(&mut self, mut standing: Standing) {
        match self.page {
            Some(ask) if standing.page < ask => standing.signing = true,
            _ => self.page = None,
        }
        self.tube = standing;
    }

    /// A TV's code is to be asked for, or what became of the last one is forgotten. That is so from here on.
    pub fn link(&mut self, code: Option<String>) {
        self.tube.linking = match code {
            Some(_) => Linking::Asks,
            None => Linking::No,
        };
        self.order(Order::Link(code));
    }

    /// The interface is in another language: all that shows something draws it anew.
    pub fn relabel(&self) {
        self.order(Order::Language);
        (self.bell)();
    }

    /// It is over, and takes no hotkey any more.
    pub fn close(&mut self) {
        self.closed = true;
        (self.bell)();
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// From now on the cover of what plays is there for the strip.
    pub fn want_covers(&mut self) {
        self.cover.get_or_insert_default();
    }

    /// Whether there is to be a strip.
    pub fn has_strip(&self) -> bool {
        self.cover.is_some()
    }

    /// The TVs, and the one that is to show what plays.
    pub fn screens(&self) -> &Screens {
        &self.screens
    }

    /// Something was heard of the TVs, or is wanted of them.
    pub fn screen(&mut self, change: impl FnOnce(&mut Screens)) {
        change(&mut self.screens);
        // From now on its cover is there as well, or is not needed any more.
        if self.screens.wanted.is_none() {
            // One that is still on its way is not taken for the next.
            if let Some(poster) = self.poster.take() {
                self.posters = poster.asks;
            }
        } else if self.poster.is_none() {
            let asks = self.posters;
            self.poster = Some(Cover {
                asks,
                ..Cover::default()
            });
            self.follow_covers();
        }
        self.settle();
    }

    /// The cover for a TV, as the server sent it. None while it is not known what it is.
    pub fn poster(&self) -> Option<Option<Arc<Vec<u8>>>> {
        let poster = self.poster.as_ref()?;
        poster.ask.is_none().then(|| poster.here.clone())
    }

    /// The strip's, as the server sent it.
    pub fn cover(&self) -> Option<Arc<Vec<u8>>> {
        self.cover.as_ref()?.here.clone()
    }

    /// The song whose words are wanted. None while they are switched off, and for a stream.
    pub fn sung(&self) -> Option<Sung> {
        let playing = self.live()?.playing.as_ref()?;
        let sites = self.sites();
        Sung::of(playing).filter(|_| self.look.lyrics && sites.any())
    }

    /// Whom the words are asked of.
    pub fn sites(&self) -> Sites {
        Sites {
            library: self.look.library,
            amll: self.look.amll,
            lrclib: self.look.lrclib,
        }
    }

    /// The person wants to know what the words of what plays mean.
    pub fn ask_meaning(&mut self) {
        let waits = matches!(self.meaning(), Some(Asked::Waits));
        if let Some(song) = self.sung().filter(|_| !waits) {
            self.asked = Some((song, Asked::Waits, true));
            (self.bell)();
        }
    }

    /// How that goes for what plays.
    pub fn meaning(&self) -> Option<Asked> {
        let (of, how, _) = self.asked.as_ref()?;
        (self.sung()? == *of).then_some(*how)
    }

    /// What is to be asked for, once.
    pub fn wish(&mut self) -> Option<(Sung, Arc<Sheet>)> {
        let sheet = match self.words() {
            Some(Words::Timed(sheet)) => sheet.clone(),
            _ => return None,
        };
        let song = self.sung()?;
        let asked = self.asked.as_mut().filter(|a| a.2 && a.0 == song)?;
        asked.2 = false;
        // Somebody else has said it meanwhile, or it is not wanted any more.
        if sheet.meant.is_some() || !self.look.meaning {
            self.asked = None;
            return None;
        }
        Some((song, sheet))
    }

    /// It was answered, or not for that reason.
    pub fn meant(&mut self, song: &Sung, not: Option<Asked>) {
        if self.asked.as_ref().is_some_and(|a| a.0 == *song) {
            self.asked = not.map(|not| (song.clone(), not, false));
            (self.bell)();
        }
    }

    /// The words of what plays, once they are known.
    pub fn words(&self) -> Option<&Words> {
        let (of, words) = self.words.as_ref()?;
        (self.sung()? == *of).then_some(words)
    }

    /// These are the words of that song.
    pub fn learn(&mut self, song: Sung, words: Words) {
        self.words = Some((song, words));
        (self.bell)();
    }

    fn follow_covers(&mut self) {
        let playing = self.live().and_then(|z| z.playing.as_ref());
        let (live, key) = (self.live().is_some(), playing.and_then(|p| p.image.clone()));
        let follow = |cover: &mut Option<Cover>, first, side| {
            let (ask, key) = cover.as_mut()?.follow(live, &key, first)?;
            Some(Order::Picture { key, side, ask })
        };
        let asks = [
            follow(&mut self.cover, COVERS, Side::Small),
            follow(&mut self.poster, POSTERS, Side::Screen),
        ];
        asks.into_iter().flatten().for_each(|o| self.order(o));
    }

    pub fn news(&mut self, news: News) {
        if self.closed {
            return;
        }
        match news {
            News::Source { source, output } => {
                self.view = View::Looking;
                (self.source, self.chosen) = (source, output);
                (self.tube, self.page) = (Standing::default(), None);
                (self.words, self.here) = (None, None);
                self.air = air::Air::default();
            }
            News::External { all, active } => {
                self.externals = all;
                self.ext_active = active;
            }
            News::Here(standing) => self.here = standing,
            News::Tube(standing) => self.stands(standing),
            News::Said { text, wrong } => self.told.push(Told { text, wrong }),
            News::Looking => self.view = View::Looking,
            News::Found { servers, failed } => self.view = View::Found { servers, failed },
            News::Waiting { server } => self.view = View::Waiting(server),
            News::Refused(why) => self.view = View::Refused(why),
            News::Lost => {
                let zones = match std::mem::replace(&mut self.view, View::Looking) {
                    View::Zones(zones) | View::Lost(zones) => zones,
                    _ => Zones::default(),
                };
                self.view = View::Lost(zones);
            }
            News::Zones(mut zones) => {
                self.first_choice(&zones);
                self.aims.retain(|id, aim| {
                    let Some(value) = zones.value_mut(id) else {
                        return false;
                    };
                    aim.told = std::mem::replace(value, aim.to);
                    !aim.arrived()
                });
                self.view = View::Zones(zones);
                self.follow();
            }
            News::Volume { ask, done } => {
                // One that was sent since, or to another output, is still on its way.
                let of = |a: &Aim| a.sent.as_ref().is_some_and(|s| s.ask == ask);
                let of = self.aims.iter().find(|(_, a)| of(a));
                let output = of.map(|(output, _)| output.clone());
                if done {
                    let aim = output.and_then(|o| self.aims.get_mut(&o));
                    if let Some(sent) = aim.and_then(|a| a.sent.as_mut()) {
                        sent.taken = true;
                    }
                    self.aims.retain(|_, aim| !aim.arrived());
                    self.follow();
                    return;
                }
                if let Some(output) = output {
                    self.give_up(&output);
                    self.held.take_if(|h| h.output == output);
                }
            }
            News::Queue { ask, items } => {
                if let Some(queue) = self.queue.as_mut().filter(|q| q.ask == ask) {
                    queue.items = items.map_or(Items::None, |i| Items::Told(i.into()));
                }
            }
            News::Picture {
                key,
                side,
                ask,
                picture,
            } => match &mut self.cover {
                _ if ask >= POSTERS => {
                    if let Some(poster) = &mut self.poster {
                        poster.came(ask, picture);
                    }
                }
                Some(cover) if ask >= COVERS => cover.came(ask, picture),
                // Nobody would take it.
                Some(_) if !self.watched => {}
                _ => self.pictures.push((key, side, ask, picture)),
            },
            News::Moved { ask, done } => {
                self.moved = Some((ask, done));
                if let Some((_, output)) = self.moving.take_if(|m| m.0 == ask).filter(|_| done) {
                    self.order(Order::Keep(output.clone()));
                    self.chosen = Some(output);
                    self.moved_on();
                }
            }
            News::Keys { keys, taken, kept } => {
                // Each time they are set is answered. One that was set since is newer than what is told here.
                self.sets -= usize::from(kept.is_some()).min(self.sets);
                if self.sets == 0 {
                    self.keys = Some((keys, taken));
                }
                if kept == Some(false) {
                    self.say(Text::new(
                        "快捷键没有保存好，请再设置一次",
                        "Couldn’t save the shortcut. Set it again",
                    ));
                }
            }
            News::Unkept => {
                self.say(Text::new("本机未能保存播放器设置。重新启动后可能需要重新选择设备或授权", "Couldn’t save the player’s settings on this PC. After a restart, you may need to choose the speaker or connect again"));
            }
            News::Failed => self.say(match self.source {
                Source::Roon => Text::new("Roon 没有执行这个操作", "Roon didn’t do that"),
                Source::YouTube | Source::External => {
                    Text::new("没有执行这个操作", "That didn’t work")
                }
            }),
        }
        self.settle();
    }

    /// Whatever changed, the rest is made to fit, and the window hears of it.
    fn settle(&mut self) {
        self.settle_air();
        if !matches!(self.view, View::Zones(_)) {
            self.aims.clear();
            (self.held, self.moving) = (None, None);
            // All of it is asked for again when there is a server again.
            if self.queue.take().is_some() {
                self.losses += 1;
            }
        } else {
            let shown = self.shown().map(|z| z.id.clone());
            if shown != self.queue.as_ref().map(|q| q.zone.clone()) {
                self.queue = None;
                match shown {
                    Some(zone) => {
                        self.asks += 1;
                        let ask = self.asks;
                        self.order(Order::Queue {
                            zone: zone.clone(),
                            ask,
                        });
                        let items = Items::Waited;
                        self.queue = Some(Queue { ask, zone, items });
                    }
                    None => self.order(Order::Unqueue),
                }
            }
        }
        self.count_songs();
        self.follow_covers();
        (self.bell)();
    }

    fn say(&mut self, text: impl Into<Phrase>) {
        let (text, wrong) = (text.into(), true);
        self.told.push(Told { text, wrong });
    }

    /// With nothing chosen before: the only zone, or the only one that plays. It stays chosen when another starts.
    fn first_choice(&mut self, zones: &Zones) {
        if self.chosen.is_some() {
            return;
        }
        let only = zones.only();
        self.chosen = only.and_then(|z| z.outputs.first()).map(|o| o.id.clone());
        if let Some(output) = &self.chosen {
            // The next window chooses anew, but a hotkey is for this one.
            self.order(Order::Shown(output.clone()));
        }
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    /// The zone that is shown, also the one from before the connection broke.
    pub fn shown(&self) -> Option<&Zone> {
        self.view.zones()?.with(self.chosen.as_ref()?)
    }

    /// The same, while it can be asked for something.
    pub fn live(&self) -> Option<&Zone> {
        self.shown().filter(|_| matches!(self.view, View::Zones(_)))
    }

    /// An output of it, for what is played.
    pub fn output(&self) -> Option<&str> {
        self.live()?;
        self.chosen.as_deref()
    }

    pub fn queue(&self) -> Option<&Queue> {
        self.queue.as_ref()
    }

    pub fn keys(&self) -> Option<&(Keys, Vec<Press>)> {
        self.keys.as_ref()
    }

    /// Another one for `press`, and none when it is empty. It is shown at once, and what is set next goes on from it.
    pub fn set_key(&mut self, press: Press, combo: String) {
        if let Some((keys, _)) = &self.keys {
            let mut keys = keys.clone();
            keys.set(press, combo);
            self.set_keys(keys);
        }
    }

    /// The same for all of them.
    pub fn set_keys(&mut self, new: Keys) {
        let Some((keys, taken)) = &mut self.keys else {
            return;
        };
        taken.retain(|p| keys.of(*p) == new.of(*p));
        keys.clone_from(&new);
        self.sets += 1;
        self.order(Order::Keys(new));
    }

    pub fn look(&self) -> Look {
        self.look
    }

    /// The look from the time before.
    pub fn looks(&mut self, look: Look) {
        self.look = look;
    }

    /// Another look, which is remembered.
    pub fn set_look(&mut self, look: Look) {
        if self.look != look {
            let sites = self.sites();
            self.look = look;
            if self.sites() != sites {
                self.words = None;
            }
            self.order(Order::Look(look));
            self.settle();
        }
    }

    pub fn song(&self) -> u64 {
        self.song.1
    }

    pub fn losses(&self) -> u64 {
        self.losses
    }

    pub fn take_pictures(&mut self) -> Vec<Picture> {
        std::mem::take(&mut self.pictures)
    }

    pub fn take_told(&mut self) -> Vec<Told> {
        std::mem::take(&mut self.told)
    }

    pub fn order(&self, order: Order) {
        let _ = self.orders.send(Input::Order(order));
    }

    /// The strip is to show the lists that a song can go to, or not any more, and at once.
    pub(crate) fn save_in_strip(&mut self, until: Option<(u64, Instant)>) {
        self.strip_saves = until;
        (self.bell)();
    }

    /// Another zone, by its id.
    pub fn choose_zone(&mut self, id: &str) {
        let View::Zones(zones) = &self.view else {
            return;
        };
        let zone = zones.all.iter().find(|z| z.id == id);
        if let Some(output) = zone.and_then(|z| z.outputs.first()) {
            let output = output.id.clone();
            self.order(Order::Keep(output.clone()));
            self.chosen = Some(output);
            self.moving = None;
            self.settle();
        }
    }

    /// `what` is as the server calls it, and was drawn as that: a press made just as things changed elsewhere does not do
    /// the opposite.
    pub fn control(&self, what: &'static str) {
        if let Some(zone) = self.live() {
            let zone = zone.id.clone();
            self.order(Order::Control { zone, what });
        }
    }

    pub fn set(&self, name: &'static str, to: Value) {
        if let Some(zone) = self.live() {
            let zone = zone.id.clone();
            self.order(Order::Setting { zone, name, to });
        }
    }

    /// `song` is the one whose bar was pressed.
    pub fn seek(&self, song: u64, to: i32) {
        if let Some(zone) = self.live().filter(|z| z.seek && song == self.song.1) {
            let zone = zone.id.clone();
            self.order(Order::Seek { zone, to });
        }
    }

    /// `ask` is the queue's: another zone's has items of the same numbers. The item may have gone since it was drawn.
    pub fn play_from(&self, ask: u64, item: u64) {
        let there = |q: &&Queue| match &q.items {
            Items::Told(items) => q.ask == ask && items.iter().any(|i| i.id == item),
            _ => false,
        };
        if let Some(queue) = self.queue.as_ref().filter(there) {
            let zone = queue.zone.clone();
            self.order(Order::PlayFrom { zone, item });
        }
    }

    /// A hotkey was pressed while the window is open. False when it is not any more, or when there may be zones in a
    /// moment: then nothing is done.
    pub fn hotkey(&mut self, press: Press, by: Instant) -> bool {
        if self.closed || matches!(self.view, View::Looking | View::Lost(_)) {
            return false;
        }
        let done = match self.live() {
            Some(zone) => zone.pressed(press).map(|what| (zone.id.clone(), what)),
            None => Err(Text::new(
                "还没有连上 Roon，或没有选择播放区域",
                "Roon isn’t connected, or no zone is chosen",
            )),
        };
        match done {
            Ok((zone, what)) => self.order(Order::Press { zone, what, by }),
            Err(why) => {
                self.say(why);
                (self.bell)();
            }
        }
        true
    }

    /// Every output of the zone that can be muted, or be heard again.
    pub fn mute(&self, on: bool) {
        for output in self.live().iter().flat_map(|z| &z.outputs) {
            if output.volume.as_ref().and_then(|v| v.muted) == Some(!on) {
                let output = output.id.clone();
                self.order(Order::Mute { output, on });
            }
        }
    }

    /// An output of the zone, as long as it is one. It may play in another by the time it is pressed.
    fn own(&self, output: &str) -> Option<&Output> {
        self.live()?.outputs.iter().find(|o| o.id == output)
    }

    /// The same of another zone, which has it still.
    pub fn volume(&self, zone: Option<&str>, output: &str) -> Option<&Volume> {
        let Some(zone) = zone else {
            return self.own(output)?.volume.as_ref();
        };
        let View::Zones(zones) = &self.view else {
            return None;
        };
        let zone = zones.all.iter().find(|z| z.id == zone)?;
        let output = zone.outputs.iter().find(|o| o.id == output)?;
        output.volume.as_ref()
    }

    /// One step louder or quieter, unless the output left the zone since the button or the bar was drawn: another zone's
    /// volume is left alone.
    pub fn nudge(&mut self, output: &str, up: bool) {
        self.nudge_in(None, output, up);
    }

    /// The same of an output that was drawn in this zone, which may be another than the one that is shown.
    pub fn nudge_in(&mut self, zone: Option<&str>, output: &str, up: bool) {
        let Some(volume) = self.volume(zone, output) else {
            return;
        };
        if volume.blind() {
            let output = output.into();
            return self.order(Order::Nudge { output, up });
        }
        if let Some(to) = volume.value.and_then(|v| volume.stepped(v, up)) {
            self.aim(output, to);
            self.send(output);
        }
    }

    /// The person wants it there, and sees it there from now on.
    fn aim(&mut self, output: &str, to: f64) {
        let View::Zones(zones) = &mut self.view else {
            return;
        };
        let Some(value) = zones.value_mut(output).filter(|v| !near(**v, to)) else {
            return;
        };
        let told = std::mem::replace(value, to);
        let aim = self.aims.entry(output.into());
        aim.and_modify(|a| a.to = to).or_insert(Aim {
            to,
            told,
            sent: None,
        });
    }

    /// It does not get there: what the server says is shown again.
    fn give_up(&mut self, output: &str) {
        let Some(aim) = self.aims.remove(output) else {
            return;
        };
        if let View::Zones(zones) = &mut self.view {
            if let Some(value) = zones.value_mut(output) {
                *value = aim.told;
            }
        }
    }

    /// Asks the server for where that output is wanted, unless it was asked for that already.
    fn send(&mut self, output: &str) {
        let Some(aim) = self.aims.get_mut(output) else {
            return;
        };
        let to = aim.to;
        if aim.sent.as_ref().is_some_and(|s| near(s.to, to)) {
            return;
        }
        self.asks += 1;
        let ask = self.asks;
        aim.sent = Some(Sent {
            ask,
            to,
            at: Instant::now(),
            taken: false,
        });
        let output = output.into();
        self.order(Order::Volume { output, to, ask });
        // It is to be looked again whether it got there.
        (self.bell)();
    }

    /// The person holds the volume and moved it here, as a part of all there is.
    #[cfg(test)]
    pub fn hold(&mut self, output: &str, part: f64) {
        self.hold_in(None, output, part);
    }

    /// The same as with [`Self::nudge_in`].
    pub fn hold_in(&mut self, zone: Option<&str>, output: &str, part: f64) {
        let volume = self.volume(zone, output).filter(|v| v.value.is_some());
        let Some(to) = volume.and_then(|v| v.at(part)) else {
            return;
        };
        if self.held.as_ref().is_some_and(|h| h.output != output) {
            self.let_go();
        }
        self.held = Some(Held {
            zone: zone.map(String::from),
            output: output.into(),
        });
        self.aim(output, to);
        self.follow();
    }

    /// Sends where the volume is held, and gives up what did not get there. To be called again while [`Self::waits`].
    pub fn follow(&mut self) {
        if let Some(held) = &self.held {
            let volume = self.volume(held.zone.as_deref(), &held.output);
            let output = held.output.clone();
            if volume.is_none_or(|v| v.value.is_none()) {
                self.held = None;
                // Nor is it sent any more: it is another zone's now.
                self.give_up(&output);
            } else {
                let sent = self.aims.get(&output).map(|a| a.sent.as_ref());
                let may = |s: &Sent| {
                    let since = s.at.elapsed();
                    since >= REPORT || s.taken && since >= PACE
                };
                if sent.is_some_and(|s| s.is_none_or(may)) {
                    self.send(&output);
                }
            }
        }
        let late = |a: &Aim| a.sent.as_ref().is_none_or(|s| s.at.elapsed() >= REPORT);
        let late = self.aims.iter().filter(|(_, a)| late(a));
        let late: Vec<String> = late.map(|(output, _)| output.clone()).collect();
        if !late.is_empty() {
            late.iter().for_each(|output| self.give_up(output));
            (self.bell)();
        }
    }

    /// Where it is held.
    #[cfg(test)]
    pub fn held_at(&self) -> Option<f64> {
        let held = self.held.as_ref()?;
        self.volume(held.zone.as_deref(), &held.output)?.value
    }

    #[cfg(test)]
    pub fn holds(&self) -> bool {
        self.held.is_some()
    }

    /// Whether [`Self::follow`] has something to do.
    pub fn waits(&self) -> bool {
        self.held.is_some() || !self.aims.is_empty()
    }

    /// The person let go of it: that is where it goes.
    pub fn let_go(&mut self) {
        let Some(held) = self.held.take() else { return };
        self.send(&held.output);
        // Who sets how loud it is wants to hear it.
        let volume = self.volume(held.zone.as_deref(), &held.output);
        if volume.and_then(|v| v.muted) == Some(true) {
            let (output, on) = (held.output, false);
            self.order(Order::Mute { output, on });
        }
    }

    /// These outputs can play the same as the zone that is shown, and are in another one.
    pub fn joinable(&self) -> Vec<(&Zone, &Output)> {
        let (Some(zone), Some(zones)) = (self.shown(), self.view.zones()) else {
            return vec![];
        };
        let first = zone.outputs.first();
        let fits = |o: &Output| first.is_some_and(|f| f.fitting.contains(&o.id));
        let others = zones.all.iter().filter(|z| z.id != zone.id);
        let outputs = others.flat_map(|z| z.outputs.iter().map(move |o| (z, o)));
        outputs.filter(|(_, o)| fits(o)).collect()
    }

    /// An output plays the same as the zone from now on. What it names has to be there still, and fit still.
    pub fn join(&self, output: &str) {
        let fits = self.joinable().iter().any(|(_, o)| o.id == output);
        if let Some(zone) = self.live().filter(|_| fits) {
            // The first one's queue is the one that stays.
            let outputs = zone.outputs.iter().map(|o| o.id.as_str()).chain([output]);
            self.order(Order::Group(outputs.map(Into::into).collect()));
        }
    }

    /// Or plays by itself again.
    pub fn part(&mut self, output: &str) {
        let Some(zone) = self.live() else { return };
        let mut others = zone.outputs.iter().filter(|o| o.id != output);
        let stays = others.next().map(|o| o.id.clone());
        if let (Some(stays), true) = (stays, zone.outputs.iter().any(|o| o.id == output)) {
            self.order(Order::Ungroup(output.into()));
            if self.chosen.as_deref() == Some(output) {
                // What plays goes on in the others, and that is what is shown.
                self.order(Order::Keep(stays.clone()));
                self.chosen = Some(stays);
            }
        }
    }

    /// An output of the zone goes to sleep, or wakes up.
    pub fn sleep(&self, output: &str, on: bool) {
        if self.own(output).is_some() {
            let output = output.into();
            self.order(Order::Sleep { output, on });
        }
    }

    /// What plays goes on in another zone, which is shown then.
    pub fn transfer(&mut self, zone: &str) {
        let View::Zones(zones) = &self.view else {
            return;
        };
        let to = zones.all.iter().find(|z| z.id == zone);
        let to = to.and_then(|z| z.outputs.first()).map(|o| o.id.clone());
        let (Some(from), Some(to)) = (self.chosen.clone(), to) else {
            return;
        };
        self.asks += 1;
        let ask = self.asks;
        self.moving = Some((ask, to.clone()));
        self.order(Order::Transfer { from, to, ask });
    }

    fn count_songs(&mut self) {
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
            // told how long all take, it may be the one before: rather a bar that has to be pressed again than one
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::zone;
    use serde_json::json;
    use std::sync::mpsc::{channel, Receiver};
    use std::sync::Arc;

    struct Test {
        player: Player,
        orders: Receiver<Input>,
        zones: Zones,
    }

    fn test(chosen: Option<&str>) -> Test {
        let (tx, orders) = channel();
        let mut player = Player::new(tx, Arc::new(|| ()));
        player.choose(chosen.map(Into::into));
        let zones = Zones::default();
        Test {
            player,
            orders,
            zones,
        }
    }

    impl Test {
        fn told(&mut self, outcome: &str, body: Value) {
            self.zones.hear(outcome, &body);
            self.player.news(News::Zones(self.zones.clone()));
        }

        fn ordered(&self) -> Vec<Order> {
            let order = |i| match i {
                Input::Order(order) => order,
                _ => panic!(),
            };
            self.orders.try_iter().map(order).collect()
        }

        fn shown(&self) -> Option<&str> {
            self.player.shown().map(|z| z.id.as_str())
        }
    }

    fn queue(zone: &str, ask: u64) -> Order {
        let zone = zone.into();
        Order::Queue { zone, ask }
    }

    #[test]
    fn the_one_that_plays_is_taken_and_stays() {
        let mut t = test(None);
        let two = |one, two| json!([zone(1, one, "A", 1), zone(2, two, "B", 2)]);
        t.told("Subscribed", json!({"zones": two("paused", "paused")}));
        assert_eq!((t.shown(), t.ordered()), (None, vec![]));
        t.told("Subscribed", json!({"zones": two("paused", "playing")}));
        assert_eq!(t.shown(), Some("z2"));
        assert_eq!(t.ordered(), [Order::Shown("o2".into()), queue("z2", 1)]);
        t.told("Subscribed", json!({"zones": two("playing", "paused")}));
        assert_eq!((t.shown(), t.ordered()), (Some("z2"), vec![]));
        // Only when the person chooses it.
        t.player.choose_zone("z1");
        assert_eq!(t.shown(), Some("z1"));
        assert_eq!(t.ordered(), [Order::Keep("o1".into()), queue("z1", 2)]);
        t.player.choose_zone("z9");
        assert_eq!(t.ordered(), []);
        // The zone it was in is gone, and with it its queue.
        t.told("Changed", json!({"zones_removed": ["z1"]}));
        assert_eq!((t.shown(), t.ordered()), (None, vec![Order::Unqueue]));
    }

    #[test]
    fn a_queue_is_the_shown_zones() {
        let mut t = test(Some("o1"));
        let two = json!([zone(1, "playing", "A", 1), zone(2, "playing", "B", 2)]);
        t.told("Subscribed", json!({"zones": two}));
        assert_eq!(t.ordered(), [queue("z1", 1)]);
        let items = |id: u64| {
            let body = json!({"items": [{"queue_item_id": id}]});
            Some(crate::queue::items(&body))
        };
        t.player.news(News::Queue {
            ask: 1,
            items: items(7),
        });
        let listed = |t: &Test| match &t.player.queue().unwrap().items {
            Items::Told(items) => items.iter().map(|i| i.id).collect(),
            _ => vec![],
        };
        assert_eq!(listed(&t), [7]);
        t.player.play_from(1, 7);
        let zone = "z1".into();
        assert_eq!(t.ordered(), [Order::PlayFrom { zone, item: 7 }]);
        // Another took its place, and then there is none.
        for items in [items(8), None] {
            t.player.news(News::Queue { ask: 1, items });
            t.player.play_from(1, 7);
            assert_eq!(t.ordered(), []);
        }
        t.player.choose_zone("z2");
        // Late, and of the other one.
        t.player.news(News::Queue {
            ask: 1,
            items: items(8),
        });
        assert_eq!(listed(&t), [0; 0]);
        t.ordered();
        t.player.play_from(1, 7);
        assert_eq!(t.ordered(), []);
        t.player.news(News::Queue {
            ask: 2,
            items: None,
        });
        assert!(matches!(t.player.queue().unwrap().items, Items::None));
        // It is asked for anew once the server is back.
        t.player.news(News::Lost);
        assert!(t.player.queue().is_none() && t.player.losses() == 1);
        assert_eq!(t.shown(), Some("z2"));
        t.told("Changed", json!({}));
        assert_eq!(t.ordered(), [queue("z2", 3)]);
    }

    #[test]
    fn with_no_connection_nothing_is_asked() {
        let mut t = test(Some("o1"));
        t.told(
            "Subscribed",
            json!({"zones": [zone(1, "playing", "A", 30)]}),
        );
        t.player.news(News::Lost);
        t.ordered();
        // What played is still seen.
        assert_eq!(t.shown(), Some("z1"));
        assert_eq!(t.player.output(), None);
        t.player.control("pause");
        t.player.set("shuffle", json!(true));
        t.player.seek(t.player.song(), 5);
        t.player.nudge("o1", true);
        t.player.hold("o1", 0.1);
        t.player.mute(true);
        t.player.sleep("o1", true);
        t.player.choose_zone("z1");
        assert_eq!(t.ordered(), []);
        let far = Instant::now() + REPORT;
        assert!(!t.player.hotkey(Press::Play, far));
    }

    #[test]
    fn a_press_on_the_bar_is_for_the_song_it_was_drawn_for() {
        let mut t = test(None);
        let song = |name: &str, queue: u64, left: Option<f64>, at: f64| {
            let mut told = zone(1, "playing", name, 30);
            told["is_seek_allowed"] = json!(true);
            told["queue_items_remaining"] = json!(queue);
            told["queue_time_remaining"] = json!(left);
            told["now_playing"]["seek_position"] = json!(at);
            json!({"zones": [told]})
        };
        let mut next = |told: Value| {
            let before = t.player.song();
            t.told("Subscribed", told);
            let now = t.player.song();
            t.ordered();
            t.player.seek(before, 90);
            assert_eq!(t.ordered().is_empty(), before != now);
            before != now
        };
        assert!(next(song("A", 5, Some(900.), 60.)));
        assert!(!next(song("A", 5, Some(899.), 61.)));
        // Moved back, with the queue as it was.
        assert!(!next(song("A", 5, Some(950.), 10.)));
        assert!(next(song("B", 4, Some(700.), 0.)));
        // The same song again, after it and before it.
        assert!(next(song("B", 3, Some(500.), 0.)));
        assert!(next(song("B", 4, Some(700.), 0.)));
        // Another was queued.
        assert!(!next(song("B", 5, Some(950.), 0.)));
        assert!(next(song("B", 6, None, 0.)));
    }

    fn volume(value: f64, limit: i32) -> Value {
        let mut told = zone(1, "playing", "A", 30);
        told["outputs"][0]["volume"]["value"] = json!(value);
        told["outputs"][0]["volume"]["soft_limit"] = json!(limit);
        json!({"zones": [told]})
    }

    fn sent(t: &Test) -> Vec<f64> {
        let to = |o| match o {
            Order::Volume { to, .. } => Some(to),
            _ => None,
        };
        t.ordered().into_iter().filter_map(to).collect()
    }

    #[test]
    fn one_volume_at_a_time_and_never_over_the_limit() {
        let mut t = test(None);
        t.told("Subscribed", volume(49., 50));
        t.player.nudge("o1", true);
        t.player.nudge("o1", true);
        assert_eq!(sent(&t), [50.]);
        t.told("Subscribed", volume(50., 50));
        t.player.nudge("o1", true);
        assert_eq!(sent(&t), [0.; 0]);
        t.player.nudge("o1", false);
        assert_eq!(sent(&t), [49.]);
        // The server says no: it can be tried again at once.
        let ask = t.player.asks;
        t.player.news(News::Volume { ask, done: false });
        t.player.nudge("o1", false);
        assert_eq!(sent(&t), [49.]);
    }

    /// What is shown of it.
    fn shown(t: &Test) -> f64 {
        t.player.volume(None, "o1").unwrap().value.unwrap()
    }

    fn answer(t: &mut Test, done: bool) {
        let ask = t.player.asks;
        t.player.news(News::Volume { ask, done });
    }

    #[test]
    fn a_volume_goes_up_as_it_goes_down_and_is_shown_there_at_once() {
        for (part, to) in [(1., 60.), (0.1, 6.)] {
            let mut t = test(None);
            t.told("Subscribed", volume(30., 60));
            // A bar's end is the limit, not all there is.
            t.player.hold("o1", part);
            assert_eq!((sent(&t), shown(&t)), (vec![to], to));
            // What the server says meanwhile is from before.
            t.told("Subscribed", volume(30., 60));
            assert_eq!((sent(&t), shown(&t)), (vec![], to));
            t.player.let_go();
            // The answer comes before what it is by then, or after it.
            if part == 1. {
                answer(&mut t, true);
                t.told("Subscribed", volume(to, 60));
            } else {
                t.told("Subscribed", volume(to, 60));
                answer(&mut t, true);
            }
            assert_eq!((sent(&t), shown(&t)), (vec![], to));
            assert!(!t.player.waits());
        }
    }

    #[test]
    fn a_volume_that_is_taken_back_does_not_stay_where_it_was_sent() {
        let mut t = test(None);
        t.told("Subscribed", volume(30., 100));
        t.player.hold("o1", 0.8);
        t.player.hold("o1", 0.3);
        // From before the first of them.
        t.told("Subscribed", volume(30., 100));
        t.player.let_go();
        assert_eq!(sent(&t), [80., 30.]);
        // Still from before, and then what the first one did.
        for value in [30., 80.] {
            t.told("Subscribed", volume(value, 100));
            assert_eq!(shown(&t), 30.);
        }
        answer(&mut t, true);
        t.told("Subscribed", volume(30., 100));
        assert_eq!((sent(&t), shown(&t)), (vec![], 30.));
        assert!(!t.player.waits());
    }

    #[test]
    fn a_volume_that_is_moved_is_sent_no_faster_than_it_is_answered() {
        let mut t = test(None);
        t.told("Subscribed", volume(30., 100));
        t.player.hold("o1", 0.4);
        t.player.hold("o1", 0.5);
        std::thread::sleep(PACE);
        t.player.follow();
        assert_eq!((sent(&t), shown(&t)), (vec![40.], 50.));
        // Without a word of how loud it is by now.
        answer(&mut t, true);
        assert_eq!(sent(&t), [50.]);
        answer(&mut t, true);
        t.player.hold("o1", 0.6);
        assert_eq!(sent(&t), [0.; 0], "not so soon");
        // Where it is let go is where it goes, whatever is on its way.
        t.player.hold("o1", 0.8);
        t.player.let_go();
        assert_eq!((sent(&t), t.player.holds()), (vec![80.], false));
        t.told("Subscribed", volume(50., 100));
        assert_eq!(shown(&t), 80.);
    }

    #[test]
    fn a_volume_that_does_not_get_there_is_shown_as_it_is() {
        let mut t = test(None);
        t.told("Subscribed", volume(30., 100));
        t.player.hold("o1", 0.9);
        t.told("Subscribed", volume(35., 100));
        answer(&mut t, false);
        assert_eq!((shown(&t), t.player.holds()), (35., false));
        // It is taken, and nothing comes of it.
        t.player.nudge("o1", true);
        answer(&mut t, true);
        assert_eq!(shown(&t), 36.);
        let sent = t.player.aims.get_mut("o1").unwrap().sent.as_mut().unwrap();
        sent.at = Instant::now().checked_sub(REPORT).unwrap();
        t.player.follow();
        assert_eq!((shown(&t), t.player.waits()), (35., false));
    }

    #[test]
    fn steps_are_counted_from_where_it_goes() {
        let mut t = test(None);
        t.told("Subscribed", volume(30., 100));
        (0..3).for_each(|_| t.player.nudge("o1", true));
        assert_eq!(sent(&t), [31., 32., 33.]);
    }

    #[test]
    fn what_failed_is_nothing_to_another_that_is_held() {
        let mut t = test(None);
        let mut told = zone(1, "playing", "A", 30);
        let other = zone(2, "playing", "A", 50)["outputs"][0].clone();
        told["outputs"].as_array_mut().unwrap().push(other);
        t.told("Subscribed", json!({"zones": [told]}));
        t.player.hold("o1", 0.2);
        t.player.let_go();
        let failed = t.player.asks;
        t.player.hold("o2", 0.4);
        let (ask, done) = (failed, false);
        t.player.news(News::Volume { ask, done });
        assert!(t.player.holds() && !t.player.aims.contains_key("o1"));
        answer(&mut t, false);
        assert!(!t.player.holds());
    }

    #[test]
    fn only_the_outputs_of_the_zone_are_changed() {
        let mut t = test(Some("o1"));
        let two = json!([zone(1, "playing", "A", 1), zone(2, "playing", "B", 2)]);
        t.told("Subscribed", json!({"zones": two}));
        t.ordered();
        t.player.sleep("o2", true);
        t.player.nudge("o2", true);
        t.player.hold("o2", 0.0);
        assert_eq!((t.ordered(), t.player.holds()), (vec![], false));
        t.player.sleep("o1", true);
        let (output, on) = ("o1".into(), true);
        assert_eq!(t.ordered(), [Order::Sleep { output, on }]);
        // One that is held goes to the other zone, or does not say any more where it is.
        fn both() -> Value {
            let mut one = zone(1, "playing", "A", 1);
            let other = zone(2, "playing", "A", 50)["outputs"][0].clone();
            one["outputs"].as_array_mut().unwrap().push(other);
            one
        }
        let moved = |t: &mut Test| {
            let two = json!([zone(1, "playing", "A", 1), zone(2, "playing", "A", 50)]);
            t.told("Subscribed", json!({"zones": two}));
        };
        let silent = |t: &mut Test| {
            let mut told = both();
            told["outputs"][1]["volume"]["value"] = Value::Null;
            t.told("Subscribed", json!({"zones": [told]}));
        };
        for change in [moved as fn(&mut Test), silent] {
            t.told("Subscribed", json!({"zones": [both()]}));
            t.player.hold("o2", 0.9);
            assert!(t.player.holds());
            change(&mut t);
            assert!(!t.player.holds());
        }
    }

    #[test]
    fn hotkeys_that_are_set_quickly_are_all_kept() {
        let mut t = test(None);
        t.player.set_key(Press::Play, "A".into());
        assert_eq!(t.ordered(), [], "none are known yet");
        let told = |keys: &Keys, kept| News::Keys {
            keys: keys.clone(),
            taken: vec![],
            kept,
        };
        t.player.news(told(&Keys::default(), None));
        t.player.set_key(Press::Play, "A".into());
        t.player.set_key(Press::Next, "B".into());
        let first = Keys {
            play: "A".into(),
            ..Keys::default()
        };
        let both = Keys {
            next: "B".into(),
            ..first.clone()
        };
        let orders = [first.clone(), both.clone()].map(Order::Keys);
        assert_eq!(t.ordered(), orders);
        for keys in [first, both.clone()] {
            t.player.news(told(&keys, Some(true)));
            assert_eq!(t.player.keys().unwrap().0, both);
        }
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
        t.player.mute(true);
        assert_eq!(t.ordered(), [mute("o1", true)]);
        t.player.mute(false);
        assert_eq!(t.ordered(), [mute("o2", false)]);
    }

    #[test]
    fn outputs_are_grouped_parted_and_moved_to() {
        let mut t = test(Some("o1"));
        let mut first = zone(1, "playing", "A", 30);
        first["outputs"][0]["can_group_with_output_ids"] = json!(["o1", "o2"]);
        let (second, third) = (zone(2, "paused", "B", 30), zone(3, "paused", "C", 30));
        t.told(
            "Subscribed",
            json!({"zones": [first, second.clone(), third]}),
        );
        t.ordered();
        let able: Vec<&str> = t
            .player
            .joinable()
            .iter()
            .map(|(_, o)| o.id.as_str())
            .collect();
        assert_eq!(able, ["o2"]);
        t.player.join("o3");
        assert_eq!(t.ordered(), []);
        t.player.join("o2");
        assert_eq!(t.ordered(), [Order::Group(vec!["o1".into(), "o2".into()])]);
        // Alone it cannot be parted from anything.
        t.player.part("o1");
        assert_eq!(t.ordered(), []);
        let mut both = first.clone();
        both["zone_id"] = json!("z4");
        let outputs = both["outputs"].as_array_mut().unwrap();
        outputs.push(second["outputs"][0].clone());
        t.told(
            "Changed",
            json!({"zones_removed": ["z1", "z2"], "zones_added": [both]}),
        );
        assert_eq!((t.shown(), t.ordered()), (Some("z4"), vec![queue("z4", 2)]));
        // The one it is shown by leaves: the others play on, and stay shown.
        t.player.part("o1");
        assert_eq!(
            t.ordered(),
            [Order::Ungroup("o1".into()), Order::Keep("o2".into())]
        );
        t.player.transfer("z3");
        let (from, to, ask) = ("o2".into(), "o3".into(), 3);
        assert_eq!(t.ordered(), [Order::Transfer { from, to, ask }]);
        t.player.news(News::Moved { ask, done: true });
        assert_eq!(t.shown(), Some("z3"));
        // Something else was chosen in the meantime.
        t.player.transfer("z4");
        t.player.choose_zone("z3");
        t.player.news(News::Moved { ask: 5, done: true });
        assert_eq!(t.shown(), Some("z3"));
    }

    #[test]
    fn a_hotkey_is_for_the_zone_that_is_shown() {
        let by = Instant::now() + REPORT;
        let mut t = test(None);
        assert!(!t.player.hotkey(Press::Play, by), "it may be there soon");
        t.told(
            "Subscribed",
            json!({"zones": [zone(1, "playing", "A", 30)]}),
        );
        t.ordered();
        assert!(t.player.hotkey(Press::Play, by));
        let (zone, what) = ("z1".into(), "playpause");
        assert_eq!(t.ordered(), [Order::Press { zone, what, by }]);
        assert!(t.player.hotkey(Press::Next, by));
        assert_eq!(t.ordered(), []);
        assert_eq!(&*t.player.take_told()[0].text, "没有下一首");
        t.player.close();
        assert!(!t.player.hotkey(Press::Play, by));
    }
}
