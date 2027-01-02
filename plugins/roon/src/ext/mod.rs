//! Generic local external music sources: any user-installed provider declared under
//! `<plugin-data>/sources/<id>/source.json` speaks a small JSON CLI protocol, while this plug-in handles the queue,
//! playback on Windows, lyrics, strip, and hotkeys.

pub mod kit;
pub mod manifest;
pub mod shelf;
#[cfg(test)]
mod tests;
#[allow(unsafe_code)]
mod voice;

use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use lang::{trf, Text};
use serde_json::Value;

use crate::browse::Act;
use crate::kept::Source;
use crate::link::{Desk, Input, News, Order, Side, Way};
use crate::phrase::Phrase;
use crate::queue::Queued;
use crate::tube::deck::{Deck, Track};
use crate::zones::{Again, Lines, Output, Playing, Settings, State, Volume, Zone, Zones};
use kit::Backend;
pub use manifest::{
    discover, python_text, resolve, set_python, summaries, ActionSummary, SourceSpec, SourceSummary,
};
use shelf::Shelf;
pub use voice::Voice;

/// The one output there is for an external source, and its zone.
pub const OUTPUT: &str = "external";
/// What it is called on this computer.
pub const HERE: Text = Text::new("这台电脑", "This PC");
/// Pressed later than this, Previous restarts the current track.
const ANEW: f64 = 5.0;
/// Maximum consecutive unplayable tracks to skip automatically.
const PASSED: usize = 3;
/// Ignore stale play-state reports shortly after a transport order.
const OBEYS: Duration = Duration::from_secs(2);
/// Debounce volume saves.
const SETTLED: Duration = Duration::from_secs(2);
/// Timeout waiting for playback to begin from an external provider.
const SILENT: Duration = Duration::from_secs(240);
/// Cooldown for duplicate toast messages.
const ONCE: Duration = Duration::from_secs(10);

fn as_heard(volume: f64) -> f64 {
    (volume / 100.0).clamp(0.0, 1.0).powi(3)
}

/// Why an external source request or track failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The external provider or its runtime was not found.
    Missing,
    /// The external provider requires sign-in or authorization.
    Login,
    /// The track or list was not found or is unavailable.
    Gone,
    /// The external provider returned an error or invalid reply.
    Refused,
    /// Network connection failed.
    Offline,
    /// Windows could not play the returned audio.
    Unplayable,
    /// The external provider timed out.
    Silent,
}

impl Why {
    pub fn text(self) -> Text {
        match self {
            Why::Missing => Text::new(
                "没找到外部音源程序，请在设置里检查配置",
                "External source runtime wasn’t found. Check its settings",
            ),
            Why::Login => Text::new(
                "这个外部音源需要先登录，请在设置里完成登录",
                "Sign in to this external source in Settings first",
            ),
            Why::Gone => Text::new("这首歌现在不能播放", "This song isn’t available"),
            Why::Refused => Text::new(
                "这次没能从外部音源取到这首歌，请重试",
                "Couldn’t get this song from the external source. Try again",
            ),
            Why::Offline => Text::new(
                "连不上外部音源，请检查网络",
                "Couldn’t reach the external source. Check your connection",
            ),
            Why::Unplayable => Text::new("这首歌放不出来", "Couldn’t play this song"),
            Why::Silent => Text::new("外部音源没有回应", "The external source didn’t respond"),
        }
    }

    fn is_the_songs(self) -> bool {
        matches!(self, Why::Gone | Why::Unplayable)
    }
}

/// A failure with an optional provider-supplied message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fail {
    pub why: Why,
    pub message: Option<String>,
}

impl Fail {
    pub fn plain(why: Why) -> Fail {
        Fail { why, message: None }
    }

    pub fn of(why: Why, message: Option<String>) -> Fail {
        Fail { why, message }
    }

    pub fn phrase(&self) -> Phrase {
        match &self.message {
            Some(msg) if !msg.is_empty() => msg.clone().into(),
            _ => self.why.text().into(),
        }
    }

    pub fn text(&self) -> String {
        self.phrase().to_string()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Track,
    Album,
    Artist,
    Playlist,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Track => "track",
            Kind::Album => "album",
            Kind::Artist => "artist",
            Kind::Playlist => "playlist",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct List {
    pub kind: Kind,
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub image: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Resolved {
    Track(Track),
    List(List),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub tracks: Vec<Track>,
    pub albums: Vec<List>,
    pub artists: Vec<List>,
    pub playlists: Vec<List>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listed {
    pub title: String,
    pub subtitle: String,
    pub image: Option<String>,
    pub tracks: Vec<Track>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meta {
    pub title: String,
    pub subtitle: String,
    pub image: Option<String>,
}

/// Messages from helper threads back to [`Ext`].
pub enum Heard {
    Sound(u64, Sound),
    Do(Act, Arc<Vec<Track>>),
    Soon(Track),
    Picture {
        key: String,
        side: Side,
        ask: u64,
        picture: Option<Vec<u8>>,
    },
    Told(Phrase),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Sound {
    At {
        at: f64,
        of: Option<f64>,
        plays: bool,
    },
    Over,
    Wrong(Fail),
}

type MakeVoice = Arc<dyn Fn(Arc<dyn Backend>, Sender<Input>) -> Box<dyn Voice> + Send + Sync>;

/// Dependencies for [`Ext`]. Tests inject a mock backend and voice.
pub struct Tools {
    backend: Arc<dyn Backend>,
    voice: MakeVoice,
}

impl Tools {
    pub fn from_spec(spec: SourceSpec) -> Tools {
        let backend: Arc<dyn Backend> = Arc::new(kit::Runner::new(spec));
        Tools {
            backend,
            voice: Arc::new(|backend, back| Box::new(voice::ExtVoice::new(backend, back))),
        }
    }

    #[cfg(test)]
    pub(crate) fn made(
        backend: Arc<dyn Backend>,
        voice: impl Fn(Arc<dyn Backend>, Sender<Input>) -> Box<dyn Voice> + Send + Sync + 'static,
    ) -> Tools {
        Tools {
            backend,
            voice: Arc::new(voice),
        }
    }
}

/// Runs a declared action for an external source from outside the playback loop (e.g., Settings).
pub fn run_action(
    folder: &Path,
    source_id: Option<&str>,
    action_id: &str,
) -> Result<String, String> {
    let Some(spec) = resolve(folder, source_id) else {
        return Err(Why::Missing.text().to_string());
    };
    kit::Runner::new(spec).action(action_id)
}

pub struct Ext<W> {
    desk: Desk<W>,
    inputs: Receiver<Input>,
    back: Sender<Input>,
    tools: Tools,
    shelf: Shelf,
    deck: Deck,
    voice: Option<Box<dyn Voice>>,
    run: Option<u64>,
    runs: u64,
    state: State,
    wants: bool,
    at: f64,
    of: Option<f64>,
    ordered: Instant,
    sought: Option<(f64, Instant)>,
    heard: Instant,
    begun: bool,
    passed: usize,
    queue: Option<(u64, Vec<Queued>)>,
    told: Option<Zone>,
    moved: Option<Instant>,
    trouble: Option<Fail>,
    last_told: Option<(Phrase, Instant)>,
}

enum End {
    Stop,
    Switch,
}

impl<W: Way> Ext<W> {
    pub fn new(
        desk: Desk<W>,
        tools: Tools,
        back: Sender<Input>,
        inputs: Receiver<Input>,
    ) -> Ext<W> {
        let mut deck = Deck::default();
        deck.set_shuffle(desk.kept.ext.shuffle);
        let shelf = Shelf::new(tools.backend.clone(), back.clone());
        let now = Instant::now();
        Ext {
            desk,
            inputs,
            back,
            tools,
            shelf,
            deck,
            voice: None,
            run: None,
            runs: 0,
            state: State::Stopped,
            wants: false,
            at: 0.0,
            of: None,
            ordered: now,
            sought: None,
            heard: now,
            begun: false,
            passed: 0,
            queue: None,
            told: None,
            moved: None,
            trouble: None,
            last_told: None,
        }
    }

    /// Runs until stopped or switched to another source.
    pub fn work(mut self) -> Option<(Desk<W>, Receiver<Input>)> {
        self.tell();
        let end = loop {
            let ticks = self.moved.is_some() || self.waits();
            let next = match ticks {
                true => self.inputs.recv_timeout(Duration::from_secs(1)),
                false => self
                    .inputs
                    .recv()
                    .map_err(|_| RecvTimeoutError::Disconnected),
            };
            match next {
                Ok(Input::Order(order)) => {
                    if let Some(end) = self.order(order) {
                        break end;
                    }
                }
                Ok(Input::Call {
                    method,
                    body,
                    answer,
                    opening,
                }) => self.shelf.call(method, body, answer, opening),
                Ok(Input::Ext(heard)) => self.hear(heard),
                Ok(Input::Save(_done)) => match self.moved.take() {
                    Some(_) => self.desk.save_or_warn(),
                    None => self.desk.close(),
                },
                Ok(Input::Heard(..) | Input::Here(..) | Input::Tube(_)) => {}
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break End::Stop,
            }
            self.look_at_the_time();
        };
        self.voice = None;
        if self.moved.is_some() {
            self.desk.save();
        }
        match end {
            End::Stop => {
                self.desk.close();
                None
            }
            End::Switch => Some((self.desk, self.inputs)),
        }
    }

    fn look_at_the_time(&mut self) {
        if self.moved.is_some_and(|at| at.elapsed() > SETTLED) {
            self.moved = None;
            self.desk.save_or_warn();
        }
        if self.waits() && self.heard.elapsed() > SILENT {
            self.wrong(Fail::plain(Why::Silent));
        }
    }

    fn waits(&self) -> bool {
        self.run.is_some() && matches!(self.state, State::Loading | State::Playing)
    }

    fn order(&mut self, order: Order) -> Option<End> {
        match self.desk.does(order)? {
            Order::Stop => return Some(End::Stop),
            Order::Source(source) => {
                if self.desk.kept.source != source {
                    self.desk.kept.source = source;
                    self.desk.save_or_warn();
                    return Some(End::Switch);
                }
            }
            Order::ExtSource(id) => {
                if self.desk.kept.source != Source::External
                    || self.desk.kept.ext.id.as_deref() != Some(id.as_str())
                {
                    self.desk.kept.source = Source::External;
                    self.desk.kept.ext.id = Some(id);
                    self.desk.save_or_warn();
                    return Some(End::Switch);
                }
            }
            Order::ReloadExt => {
                let _ = self.tools.backend.refresh();
                return Some(End::Switch);
            }
            Order::Language => self.tell(),
            Order::Press { by, .. } if Instant::now() > by => self.desk.way.tell(News::Failed),
            Order::Control { zone, what } | Order::Press { zone, what, .. } if zone == OUTPUT => {
                self.control(what);
            }
            Order::Setting { zone, name, to } if zone == OUTPUT => self.set(name, &to),
            Order::Seek { zone, to } if zone == OUTPUT => self.seek(f64::from(to)),
            Order::PlayFrom { zone, item } if zone == OUTPUT => {
                if self.deck.jump(item) {
                    self.begin(0.0);
                }
            }
            Order::Queue { zone, ask } if zone == OUTPUT => {
                self.queue = Some((ask, Vec::new()));
                self.tell_queue(true);
            }
            Order::Unqueue => self.queue = None,
            Order::Volume { output, to, ask } if output == OUTPUT => {
                let own = &mut self.desk.kept.ext;
                own.volume = to.clamp(0.0, 100.0);
                if let Some(voice) = &mut self.voice {
                    voice.volume(as_heard(own.volume), own.muted);
                }
                self.moved = Some(Instant::now());
                self.desk.way.tell(News::Volume { ask, done: true });
                self.tell();
            }
            Order::Mute { output, on } if output == OUTPUT => {
                let own = &mut self.desk.kept.ext;
                own.muted = on;
                if let Some(voice) = &mut self.voice {
                    voice.volume(as_heard(own.volume), own.muted);
                }
                self.moved = Some(Instant::now());
                self.tell();
            }
            Order::Picture { key, side, ask } => {
                let (backend, back) = (self.tools.backend.clone(), self.back.clone());
                std::thread::spawn(move || {
                    let picture = backend.picture(&key);
                    let _ = back.send(Input::Ext(Heard::Picture {
                        key,
                        side,
                        ask,
                        picture,
                    }));
                });
            }
            Order::Retry if self.trouble.is_some() => self.go_on(),
            _ => {}
        }
        None
    }

    fn control(&mut self, what: &str) {
        let plays = matches!(self.state, State::Playing | State::Loading);
        match what {
            "playpause" => self.control(if plays { "pause" } else { "play" }),
            "play" if !plays && self.deck.current().is_some() => {
                if self.run.is_none() {
                    return self.begin(self.at);
                }
                let now = Instant::now();
                (self.wants, self.ordered, self.heard) = (true, now, now);
                self.state = match self.begun {
                    true => State::Playing,
                    false => State::Loading,
                };
                if let Some(voice) = &mut self.voice {
                    voice.pause(false);
                }
            }
            "pause" | "stop" if plays => {
                (self.wants, self.ordered) = (false, Instant::now());
                self.state = State::Paused;
                if let Some(voice) = &mut self.voice {
                    voice.pause(true);
                }
            }
            "next" if self.deck.has_next() => {
                self.deck.next(true);
                return self.begin(0.0);
            }
            "previous" if self.at <= ANEW && self.deck.previous() => return self.begin(0.0),
            "previous" => return self.seek(0.0),
            _ => return,
        }
        self.tell();
    }

    fn set(&mut self, name: &str, to: &Value) {
        let on = to.as_bool().unwrap_or_default();
        match name {
            "shuffle" => {
                self.deck.set_shuffle(on);
                self.desk.kept.ext.shuffle = on;
                self.desk.save_or_warn();
            }
            "loop" => {
                self.deck.again = match to.as_str() {
                    Some("loop") => Again::Loop,
                    Some("loop_one") => Again::LoopOne,
                    _ => Again::Disabled,
                };
            }
            "auto_radio" => {
                let text = Text::new(
                    "外部音源没有相似音乐",
                    "This external source doesn’t support similar music",
                )
                .into();
                self.desk.way.tell(News::Said { text, wrong: false });
            }
            _ => return,
        }
        self.changed();
    }

    fn seek(&mut self, to: f64) {
        if self.deck.current().is_none() {
            return;
        }
        let to = to.clamp(0.0, self.of.unwrap_or(f64::MAX));
        self.at = to;
        if let (Some(voice), Some(_)) = (&mut self.voice, self.run) {
            self.sought = Some((to, Instant::now()));
            voice.seek(to);
        }
        self.tell();
    }

    fn begin(&mut self, from: f64) {
        let Some((_item, track)) = self.deck.current().map(|i| (i.id, i.track.clone())) else {
            return;
        };
        self.runs += 1;
        self.run = Some(self.runs);
        let now = Instant::now();
        (self.state, self.wants) = (State::Loading, true);
        self.begun = false;
        (self.at, self.of) = (from, track.length);
        (self.ordered, self.heard, self.sought) = (now, now, None);
        self.trouble = None;
        let own = &self.desk.kept.ext;
        let (volume, muted) = (own.volume, own.muted);
        let run = self.runs;
        let voice = self.voice();
        voice.volume(as_heard(volume), muted);
        voice.start(run, &track, from);
        self.changed();
    }

    fn voice(&mut self) -> &mut dyn Voice {
        if self.voice.is_none() {
            let make = self.tools.voice.clone();
            let backend = self.tools.backend.clone();
            let back = self.back.clone();
            self.voice = Some(make(backend, back));
        }
        self.voice
            .as_mut()
            .map(|voice| voice.as_mut())
            .expect("voice was created")
    }

    fn go_on(&mut self) {
        let wanted = self.wants || self.trouble.is_some();
        self.run = None;
        self.trouble = None;
        if wanted && self.deck.current().is_some() {
            self.begin(self.at);
        } else {
            self.tell();
        }
    }

    fn rest(&mut self, at: f64) {
        (self.run, self.wants, self.state, self.at) = (None, false, State::Stopped, at);
        self.trouble = None;
    }

    fn wrong(&mut self, fail: Fail) {
        self.passed += 1;
        if fail.why.is_the_songs() && self.passed <= PASSED {
            let title = self
                .deck
                .current()
                .map(|i| i.track.title.clone())
                .unwrap_or_default();
            let at = self.at;
            if self.deck.has_next() && self.deck.left().len() > 1 && self.deck.next(true) {
                let reason = fail.phrase();
                let text = Phrase::new(move || {
                    trf!("已跳过「{title}」：{reason}", "Skipped “{title}”: {reason}")
                });
                self.desk.way.tell(News::Said { text, wrong: true });
                return self.begin(0.0);
            }
            self.rest(at);
        } else {
            self.rest(self.at);
            self.voice = None;
        }
        self.passed = 0;
        let text = fail.phrase();
        self.trouble = Some(fail);
        self.desk.way.tell(News::Said { text, wrong: true });
        self.tell();
    }

    fn hear(&mut self, heard: Heard) {
        match heard {
            Heard::Sound(run, sound) if self.run == Some(run) => self.sound(sound),
            Heard::Sound(..) => {}
            Heard::Do(act, tracks) => self.act(act, &tracks),
            Heard::Soon(track) => self.voice().soon(&track),
            Heard::Picture {
                key,
                side,
                ask,
                picture,
            } => self.desk.way.tell(News::Picture {
                key,
                side,
                ask,
                picture,
            }),
            Heard::Told(text) => {
                let fresh = self
                    .last_told
                    .as_ref()
                    .is_none_or(|(last, at)| *last != text || at.elapsed() > ONCE);
                if fresh {
                    self.last_told = Some((text.clone(), Instant::now()));
                    self.desk.way.tell(News::Said { text, wrong: true });
                }
            }
        }
    }

    fn sound(&mut self, sound: Sound) {
        self.heard = Instant::now();
        match sound {
            Sound::At { at, of, plays } => {
                let late =
                    |(to, when): (f64, Instant)| when.elapsed() < OBEYS && (at - to).abs() > 3.0;
                if self.sought.is_some_and(late) {
                    return;
                }
                self.sought = None;
                if plays != self.wants {
                    if self.ordered.elapsed() < OBEYS {
                        return;
                    }
                    self.wants = plays;
                }
                if plays {
                    self.passed = 0;
                }
                self.begun = true;
                (self.at, self.of) = (at, of.or(self.of));
                self.state = if plays { State::Playing } else { State::Paused };
                self.tell();
            }
            Sound::Over => {
                if self.deck.next(false) {
                    return self.begin(0.0);
                }
                self.rest(0.0);
                self.tell();
            }
            Sound::Wrong(fail) => self.wrong(fail),
        }
    }

    fn act(&mut self, act: Act, tracks: &[Track]) {
        let tracks = tracks.to_vec();
        let Some(first) = tracks.first().cloned() else {
            return;
        };
        self.passed = 0;
        let empty = self.deck.current().is_none();
        match act {
            Act::Now if tracks.len() == 1 => self.deck.play_one(first),
            Act::Next if !empty => {
                self.deck.add_next(tracks);
                return self.changed();
            }
            Act::Queue if !empty => {
                self.deck.add_last(tracks);
                return self.changed();
            }
            Act::Now | Act::Next | Act::Queue => self.deck.play_all(tracks, false),
            Act::Shuffle => {
                self.deck.play_all(tracks, true);
                self.desk.kept.ext.shuffle = true;
                self.desk.save_or_warn();
            }
            _ => return,
        }
        self.begin(0.0);
    }

    fn changed(&mut self) {
        let ahead = self.deck.ahead().cloned();
        if let Some(voice) = &mut self.voice {
            voice.ahead(ahead.as_ref());
        }
        self.tell();
        self.tell_queue(false);
    }

    fn tell(&mut self) {
        let zone = self.zone();
        if self.told.as_ref() != Some(&zone) {
            self.told = Some(zone.clone());
            self.desk.way.tell(News::Zones(Zones { all: vec![zone] }));
        }
    }

    fn zone(&self) -> Zone {
        let own = &self.desk.kept.ext;
        let current = self.deck.current();
        let at = self.at.floor();
        let left = self.deck.left();
        let after: f64 = left.iter().skip(1).filter_map(|i| i.track.length).sum();
        let plays = matches!(self.state, State::Playing | State::Loading);
        let volume = Some(Volume {
            kind: Some("number".into()),
            min: Some(0.0),
            max: Some(100.0),
            value: Some(own.volume),
            step: Some(1.0),
            muted: Some(own.muted),
            ..Volume::default()
        });
        Zone {
            id: OUTPUT.into(),
            name: HERE.s().into(),
            state: self.state,
            outputs: vec![Output {
                id: OUTPUT.into(),
                name: HERE.s().into(),
                volume,
                fitting: vec![],
                sources: vec![],
            }],
            previous: current.is_some(),
            next: self.deck.has_next(),
            pause: plays,
            play: !plays && current.is_some(),
            seek: current.is_some() && self.of.is_some(),
            queue: Some(left.len() as u64),
            left: self.of.map(|of| (of - at).max(0.0) + after),
            playing: current.map(|i| Playing {
                lines: lines(&i.track),
                length: self.of,
                position: Some(at),
                image: i.track.image.clone(),
            }),
            settings: Some(Settings {
                shuffle: self.deck.shuffles(),
                again: self.deck.again,
                radio: false,
            }),
        }
    }

    fn tell_queue(&mut self, force: bool) {
        let Some((ask, told)) = &mut self.queue else {
            return;
        };
        let items: Vec<Queued> = self
            .deck
            .left()
            .iter()
            .enumerate()
            .map(|(n, i)| Queued {
                id: i.id,
                lines: lines(&i.track),
                length: i.track.length,
                image: i.track.image.clone(),
                first: n == 0,
            })
            .collect();
        if force || items != *told {
            *told = items.clone();
            self.desk.way.tell(News::Queue {
                ask: *ask,
                items: Some(items),
            });
        }
    }
}

fn lines(track: &Track) -> Lines {
    Lines {
        line1: Some(track.title.clone()),
        line2: (!track.artist.is_empty()).then(|| track.artist.clone()),
        line3: (!track.album.is_empty()).then(|| track.album.clone()),
    }
}
