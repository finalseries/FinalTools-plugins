//! The one thread that speaks with the Roon Server: it finds the server, connects, registers this extension, listens to
//! the zones and does what the person asks. Whatever breaks, it starts over, until it is told to stop.

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::air::Far;
use crate::browse;
use crate::here::{self, Here};
use crate::kept::{Kept, Look, Source};
use crate::keys::{Keys, Press};
use crate::moo::{Body, Message, Verb};
use crate::phrase::Phrase;
use crate::queue::{self, Queued};
use crate::random;
use crate::socket;
use crate::sood::Server;
use crate::stage::Nest;
use crate::tube;
use crate::zones::{clean, Zones};

/// Roon knows this extension by it. Another one would have to be enabled anew by everybody.
const EXTENSION: &str = "com.finalseries.finaltools.roon";
const WEBSITE: &str = "https://github.com/finalseries/FinalTools-plugins";
const REGISTRY: &str = "com.roonlabs.registry:1";
const TRANSPORT: &str = "com.roonlabs.transport:2";
const IMAGE: &str = "com.roonlabs.image:1";
const PAIRING: &str = "com.roonlabs.pairing:1";
const PING: &str = "com.roonlabs.ping:1";
/// The first port a Roon Server tries, for an address typed without one.
const USUAL_PORT: u16 = 9330;
/// After so many attempts for nothing they are made less often, until the person looks.
const TRIES: u32 = 20;
/// How large a cover is wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    /// What plays, on a TV.
    Screen,
    /// What plays.
    Large,
    /// One of the covers of the person's own lists.
    Middle,
    /// One in a list.
    Small,
}

impl Side {
    /// In pixels: twice what the window draws it with, for a screen at 200 %; and what a TV draws it with.
    pub(crate) fn pixels(self) -> u32 {
        match self {
            Side::Screen => 800,
            Side::Large => 512,
            Side::Middle => 224,
            Side::Small => 144,
        }
    }
}

/// Where a song is to go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// The list with this id, which is called this.
    List(String, String),
    /// One that is made for it, with this name.
    New(String),
}

impl Target {
    /// What the list is called.
    pub fn name(&self) -> &str {
        match self {
            Target::List(_, name) | Target::New(name) => name,
        }
    }
}

/// What the person, or the window for them, wants.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    /// `play`, `pause`, `stop`, `previous` or `next`.
    Control {
        zone: String,
        what: &'static str,
    },
    /// The same from a hotkey, which is not done any more after `by`.
    Press {
        zone: String,
        what: &'static str,
        by: Instant,
    },
    /// One of the zone's settings and what it is to be, as the server calls them.
    Setting {
        zone: String,
        name: &'static str,
        to: Value,
    },
    /// Seconds from the start of what plays.
    Seek {
        zone: String,
        to: i32,
    },
    /// Go on from this item of the queue.
    PlayFrom {
        zone: String,
        item: u64,
    },
    /// Tell the zone's queue from now on, and no other's.
    Queue {
        zone: String,
        ask: u64,
    },
    /// Tell no queue any more.
    Unqueue,
    /// What plays from YouTube has a heart from here on, or none any more.
    Love(bool),
    /// What was heard from YouTube is not to be known any more.
    Forget,
    /// What plays from YouTube is to be in one of the person's lists. Which there are is told next.
    Save,
    /// The song that was asked about with this number goes there.
    SaveIn {
        ask: u64,
        list: Target,
    },
    /// Claude is to choose songs that the person may like.
    Pick,
    /// These outputs play the same, which is what the first one's zone has.
    Group(Vec<String>),
    /// This output plays by itself.
    Ungroup(String),
    /// What the zone of one output has goes to the zone of the other.
    Transfer {
        from: String,
        to: String,
        /// Comes back when it is done.
        ask: u64,
    },
    /// Put an output's device to sleep, or wake it.
    Sleep {
        output: String,
        on: bool,
    },
    /// The volume to go to. Not a step from wherever it is: this one is inside the limits whatever happened meanwhile.
    Volume {
        output: String,
        to: f64,
        /// Comes back with the answer.
        ask: u64,
    },
    /// One step louder or quieter, for a volume that does not say where it is.
    Nudge {
        output: String,
        up: bool,
    },
    Mute {
        output: String,
        on: bool,
    },
    /// A cover, told as a [`News::Picture`].
    Picture {
        key: String,
        side: Side,
        /// Comes back with the answer.
        ask: u64,
    },
    /// Remember the zone of this output.
    Keep(String),
    /// The zone of this output is shown.
    Shown(String),
    /// These hotkeys from now on.
    Keys(Keys),
    /// How the window is to be the next time.
    Look(Look),
    /// The person looks: no longer rest between two attempts.
    Now,
    /// The interface is in another language: what is named here is called something else.
    Language,
    Choose(Server),
    /// A server's address as typed.
    Address(String),
    /// Leave this server and look at which there are.
    Leave,
    /// The music comes from there from now on.
    Source(Source),
    /// Switch to the external music source with this folder ID.
    ExtSource(String),
    /// Rescan local external music sources and refresh their runtime lookup.
    ReloadExt,
    /// Clear the active external source's cached runtime lookup without stopping playback.
    ClearExtCache,
    /// YouTube is played by a browser that is not seen, or not.
    Compat(bool),
    /// It is, because the other way did not do it, until the player is opened the next time. That is not remembered.
    CompatOnce,
    /// Songs of YouTube's are played as in their films, or not.
    Film(bool),
    /// Whether a film would be seen just now.
    Watch(bool),
    /// This computer is one of Roon's speakers, or not.
    Here(bool),
    /// What this computer plays is heard on the TV that shows it, or here again. With `hush` it rests first: nobody is to be
    /// surprised by it.
    Air {
        on: bool,
        hush: bool,
    },
    /// YouTube is heard on this TV, or on this computer.
    Place(Option<u64>),
    /// Link the TV that shows this code, or forget how that went the last time.
    Link(Option<String>),
    Unlink(u64),
    /// The person's own account at YouTube. The page for it is in this window, or in one of its own.
    SignIn(Option<Nest>),
    SignOut,
    /// Once more what did not play.
    Retry,
    /// No more of the ad before the song.
    Skip,
    Stop,
}

/// What there is to show.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// The music comes from there from now on, and this output was chosen there. All from before is over.
    Source {
        source: Source,
        output: Option<String>,
    },
    /// Discovered local external music sources and which one is active.
    External {
        all: Vec<crate::ext::SourceSummary>,
        active: Option<String>,
    },
    /// How it is with this computer as one of Roon's speakers; none when it is not to be one.
    Here(Option<here::Standing>),
    /// How things are with YouTube, each time that is another.
    Tube(tube::Standing),
    /// There is this to say.
    Said {
        text: Phrase,
        wrong: bool,
    },
    Looking,
    /// The servers to choose from, or none, and the typed address that did not answer.
    Found {
        servers: Vec<Server>,
        failed: Option<String>,
    },
    /// The server waits for the person to enable the extension.
    Waiting {
        server: String,
    },
    /// The server does not take the extension, and says why.
    Refused(String),
    Zones(Zones),
    /// The answer to an [`Order::Picture`].
    Picture {
        key: String,
        side: Side,
        ask: u64,
        picture: Option<Vec<u8>>,
    },
    /// What an [`Order::Queue`] is about, each time it is another. None when there is no telling.
    Queue {
        ask: u64,
        items: Option<Vec<Queued>>,
    },
    /// An [`Order::Transfer`] was done, or was not, which is told as well.
    Moved {
        ask: u64,
        done: bool,
    },
    /// The hotkeys there are, and which of them another program has.
    Keys {
        keys: Keys,
        taken: Vec<Press>,
        /// Whether they are remembered: none when they are the ones from before.
        kept: Option<bool>,
    },
    /// The local copy of the settings could not be saved.
    Unkept,
    /// The server did not do something that was asked.
    Failed,
    /// The answer to an [`Order::Volume`].
    Volume {
        ask: u64,
        done: bool,
    },
    Lost,
}

pub enum Input {
    Order(Order),
    /// A request to the server's browser, by its method. The answer's body comes back; nothing does when it was refused or
    /// there is no connection, and then the other end is told by `answer` being dropped.
    Call {
        method: &'static str,
        body: Value,
        answer: Sender<Value>,
        opening: Option<crate::finder::Opening>,
    },
    /// From the thread that listens to connection `.0`: a message, or none at its end.
    Heard(u64, Option<Vec<u8>>),
    /// From this computer as a speaker, the one with this number.
    Here(u64, here::Standing),
    /// For the source that is YouTube.
    Tube(tube::Heard),
    /// For a local external music source.
    Ext(crate::ext::Heard),
    /// What is not saved yet is to be saved now, and all goes on. The other end is dropped once that is done.
    Save(Sender<()>),
}

/// How long to wait for what. Shorter in tests.
#[derive(Clone, Copy)]
pub struct Patience {
    /// Between two attempts.
    pub rest: Duration,
    /// The same after [`TRIES`] of them: the server may be off, or the computer elsewhere, for days.
    pub long: Duration,
    /// Until a server without an answer to the registration is taken to wait for the person.
    pub enable: Duration,
    /// Until a server that was sent a token and says nothing is asked again without it: one whose leave was taken back
    /// in Roon may be passed over in silence.
    pub token: Duration,
    /// Until a silent server is asked for a sign of life, and again as long until it is given up. A Roon Server sends
    /// a ping every two seconds.
    pub silence: Duration,
}

impl Default for Patience {
    fn default() -> Patience {
        Patience {
            rest: Duration::from_secs(3),
            long: Duration::from_secs(30),
            enable: Duration::from_millis(700),
            token: Duration::from_secs(5),
            silence: Duration::from_secs(10),
        }
    }
}

/// The way out of the thread: what there is to show, what to remember, the hotkeys to hear from now on, for which it says
/// which ones another program has, and a look for servers that ends early when it meets the one named.
pub trait Way {
    fn tell(&mut self, news: News);
    /// Whether it was saved, as far as that is known.
    fn save(&mut self, kept: &Kept) -> bool;
    fn keys(&mut self, keys: &Keys) -> Vec<Press>;
    fn find(&mut self, wanted: Option<&str>) -> Vec<Server>;
}

/// What the thread has whatever it speaks with: the way out, and what is remembered.
pub struct Desk<W> {
    pub way: W,
    pub kept: Kept,
    /// The last save went wrong. It is tried once more at the end.
    pub unsaved: bool,
    /// The way of the sound to a TV.
    pub far: Arc<Far>,
}

impl<W: Way> Desk<W> {
    pub fn new(way: W, kept: Kept) -> Desk<W> {
        Desk {
            way,
            kept,
            unsaved: false,
            far: Arc::default(),
        }
    }

    pub fn save(&mut self) -> bool {
        self.kept.saved += 1;
        let saved = self.way.save(&self.kept);
        self.unsaved = !saved;
        saved
    }

    pub fn save_or_warn(&mut self) {
        if !self.save() {
            self.way.tell(News::Unkept);
        }
    }

    pub fn keys(&mut self, kept: Option<bool>) {
        let keys = self.kept.keys.clone();
        let taken = self.way.keys(&keys);
        self.way.tell(News::Keys { keys, taken, kept });
    }

    /// Does an order that is the same for every source; gives any other back.
    pub fn does(&mut self, order: Order) -> Option<Order> {
        match order {
            Order::Keys(keys) => {
                self.kept.keys = keys;
                let kept = self.save();
                self.keys(Some(kept));
            }
            Order::Look(look) => {
                self.kept.look = look;
                self.save_or_warn();
            }
            other => return Some(other),
        }
        None
    }

    /// What is remembered may not be saved yet.
    pub fn close(&mut self) {
        if self.unsaved {
            self.save();
        }
    }
}

pub struct Link<W> {
    desk: Desk<W>,
    inputs: Receiver<Input>,
    /// For the threads that listen.
    back: Sender<Input>,
    patience: Patience,
    /// The address the person typed, while it is not known to be right.
    typed: Option<String>,
    /// The person left a server: the next one is theirs to name, also when only one answers.
    choosing: bool,
    /// Leave the token out of the next registration.
    without_token: bool,
    connections: u64,
    /// Attempts since a server was there, or the person looked.
    tries: u32,
    /// This stays, and so may be a speaker.
    pub stays: bool,
    speaker: Option<Speaker>,
}

/// This computer as a speaker of the server there.
struct Speaker {
    number: u64,
    of: IpAddr,
    here: Here,
}

enum End {
    Stop,
    /// The music is to come from elsewhere.
    Switch,
    /// Start over at once.
    Again,
    /// Start over after a rest.
    Later,
}

/// What a request was about, for its answer.
enum Asked {
    Info,
    Register,
    Zones,
    Action,
    Volume(u64),
    Call(Sender<Value>),
    Picture(String, Side, u64),
    /// The subscription with this key.
    Queue(u64),
    Moved(u64),
    Life,
}

struct Talk {
    sender: socket::Sender,
    at: SocketAddr,
    began: Instant,
    heard: Instant,
    alive_asked: bool,
    requests: u64,
    asked: BTreeMap<u64, Asked>,
    /// The server's id and name, once it said them.
    server: Option<(String, String)>,
    token_sent: bool,
    /// Since when; and whether the zones came, which they do at once.
    registered: Option<Instant>,
    subscribed: bool,
    waiting_told: bool,
    zones: Zones,
    /// The queue that is told: which order it was, its zone and the key of the subscription.
    queue: Option<(u64, String, u64)>,
    queues: u64,
}

impl Drop for Talk {
    fn drop(&mut self) {
        self.sender.close();
    }
}

impl<W: Way> Link<W> {
    /// `back` leads to `inputs`.
    pub fn new(
        desk: Desk<W>,
        patience: Patience,
        back: Sender<Input>,
        inputs: Receiver<Input>,
    ) -> Link<W> {
        Link {
            desk,
            inputs,
            back,
            patience,
            typed: None,
            choosing: false,
            without_token: false,
            // What is still to come from a connection of one before this is not for it.
            connections: random() as u64 >> 1,
            tries: 0,
            stays: false,
            speaker: None,
        }
    }

    /// Until it is told to stop; then nothing comes back. All comes back when the music is to come from elsewhere.
    pub fn work(mut self) -> Option<(Desk<W>, Receiver<Input>)> {
        self.desk.way.tell(News::Looking);
        // It is asked for anew.
        self.desk.far.place(false);
        loop {
            let end = match self.reach() {
                Ok((at, connection)) => self.talk(at, connection),
                Err(end) => end,
            };
            let end = match end {
                End::Later => self.rest(),
                end => end,
            };
            match end {
                End::Stop => {
                    self.desk.close();
                    return None;
                }
                End::Switch => return Some((self.desk, self.inputs)),
                End::Again | End::Later => {}
            }
        }
    }

    /// Finds a server and connects: the one used last where it was last, or where it is now, or the only one there is.
    fn reach(&mut self) -> Result<(SocketAddr, (socket::Sender, socket::Receiver)), End> {
        if let Some(typed) = &self.typed {
            self.desk.kept.at = resolve(typed);
        }
        if let Some(at) = self.desk.kept.at {
            if let Ok(connection) = socket::connect(at) {
                return Ok((at, connection));
            }
        }
        let mut servers = self.desk.way.find(self.desk.kept.server.as_deref());
        let wanted = |s: &Server| self.desk.kept.server.as_ref().is_none_or(|id| *id == s.id);
        let mut fitting = servers.iter().filter(|s| wanted(s));
        // Nor is an address that was typed exchanged for another in silence.
        let free = !self.choosing && self.typed.is_none();
        if let (Some(server), None, true) = (fitting.next(), fitting.next(), free) {
            if let Ok(connection) = socket::connect(server.at) {
                return Ok((server.at, connection));
            }
        }
        servers.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        self.desk.way.tell(News::Found {
            servers,
            failed: self.typed.clone(),
        });
        Err(End::Later)
    }

    /// Lets some time go by, unless the person wants something.
    fn rest(&mut self) -> End {
        self.tries += 1;
        let rest = match self.tries > TRIES {
            true => self.patience.long,
            false => self.patience.rest,
        };
        let by = Instant::now() + rest;
        loop {
            match self
                .inputs
                .recv_timeout(by.saturating_duration_since(Instant::now()))
            {
                Ok(Input::Order(Order::Now)) => {
                    self.tries = 0;
                    return End::Again;
                }
                Ok(Input::Order(order)) => {
                    if let Some(end) = self.order(order) {
                        return end;
                    }
                }
                Ok(Input::Here(from, standing)) => self.speaks(from, standing),
                Ok(Input::Save(_done)) => self.desk.close(),
                Ok(Input::Heard(..) | Input::Call { .. } | Input::Tube(_) | Input::Ext(_)) => {}
                Err(RecvTimeoutError::Timeout) => return End::Again,
                Err(RecvTimeoutError::Disconnected) => return End::Stop,
            }
        }
    }

    /// An order about which server, or none of the kind.
    fn order(&mut self, order: Order) -> Option<End> {
        match self.desk.does(order)? {
            Order::Stop => return Some(End::Stop),
            Order::Source(source) => {
                if self.desk.kept.source == source {
                    return None;
                }
                self.desk.kept.source = source;
                self.desk.save_or_warn();
                return Some(End::Switch);
            }
            Order::ExtSource(id) => {
                self.desk.kept.source = Source::External;
                self.desk.kept.ext.id = Some(id);
                self.desk.save_or_warn();
                return Some(End::Switch);
            }
            Order::Keep(output) => {
                self.desk.kept.output = Some(output.clone());
                self.desk.kept.shown = Some(output);
                self.desk.save_or_warn();
                return None;
            }
            Order::Shown(output) => {
                if self.desk.kept.shown.as_ref() != Some(&output) {
                    self.desk.kept.shown = Some(output);
                    self.desk.save_or_warn();
                }
                return None;
            }
            Order::Here(on) => {
                self.desk.kept.here.on = on;
                self.desk.save_or_warn();
                self.be_speaker(self.desk.kept.at.map(|at| at.ip()));
                return None;
            }
            Order::Air { on, hush } => {
                if let Some(speaker) = self.speaker.as_ref().filter(|_| hush) {
                    speaker.here.hush();
                }
                self.desk.far.place(on);
                return None;
            }
            Order::Choose(server) => {
                self.choosing = false;
                self.typed = None;
                self.desk.kept.server = Some(server.id);
                self.desk.kept.at = Some(server.at);
            }
            Order::Address(address) => {
                self.choosing = false;
                self.typed = Some(address);
                self.desk.kept.server = None;
            }
            // Too late, or no server.
            Order::Press { .. } => {
                self.desk.way.tell(News::Failed);
                return None;
            }
            Order::Leave => {
                self.choosing = true;
                self.typed = None;
                self.desk.kept.server = None;
                self.desk.kept.at = None;
            }
            _ => return None,
        }
        self.desk.way.tell(News::Looking);
        Some(End::Again)
    }

    fn talk(
        &mut self,
        at: SocketAddr,
        (sender, mut receiver): (socket::Sender, socket::Receiver),
    ) -> End {
        self.connections += 1;
        let (number, back) = (self.connections, self.back.clone());
        std::thread::spawn(move || loop {
            let message = receiver.message().ok();
            let over = message.is_none();
            if back.send(Input::Heard(number, message)).is_err() || over {
                return;
            }
        });
        let now = Instant::now();
        let mut talk = Talk {
            sender,
            at,
            began: now,
            heard: now,
            alive_asked: false,
            requests: 0,
            asked: BTreeMap::new(),
            server: None,
            token_sent: false,
            registered: None,
            subscribed: false,
            waiting_told: false,
            zones: Zones::default(),
            queue: None,
            queues: 0,
        };
        talk.ask(REGISTRY, "info", None, Asked::Info);
        loop {
            if let Some(end) = self.look_at_the_time(&mut talk) {
                return end;
            }
            let tick = self.patience.enable / 2;
            let end = match self.inputs.recv_timeout(tick) {
                Ok(Input::Order(order)) => match talk.does(order) {
                    Some(other) => self.order(other),
                    None => None,
                },
                Ok(Input::Call {
                    method,
                    body,
                    answer,
                    ..
                }) => {
                    if talk.registered.is_some() {
                        talk.ask(browse::SERVICE, method, Some(body), Asked::Call(answer));
                    }
                    None
                }
                Ok(Input::Here(from, standing)) => {
                    self.speaks(from, standing);
                    None
                }
                Ok(Input::Save(_done)) => {
                    self.desk.close();
                    None
                }
                Ok(Input::Tube(_) | Input::Ext(_)) => None,
                Ok(Input::Heard(from, _)) if from != number => None,
                Ok(Input::Heard(_, Some(bytes))) => {
                    (talk.heard, talk.alive_asked) = (Instant::now(), false);
                    // One that does not read is passed over.
                    Message::decode(&bytes).and_then(|m| self.hear(&mut talk, m))
                }
                Ok(Input::Heard(_, None)) => {
                    self.desk.way.tell(News::Lost);
                    Some(End::Later)
                }
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => Some(End::Stop),
            };
            if let Some(end) = end {
                return end;
            }
        }
    }

    fn look_at_the_time(&mut self, talk: &mut Talk) -> Option<End> {
        let Patience {
            enable,
            token,
            silence,
            ..
        } = self.patience;
        let quiet = talk.heard.elapsed();
        let late = match (&talk.server, talk.registered) {
            (None, _) => talk.began.elapsed() > token,
            (_, Some(since)) => !talk.subscribed && since.elapsed() > token,
            _ => false,
        };
        if quiet > silence * 2 || late {
            self.desk.way.tell(News::Lost);
            return Some(End::Later);
        }
        if quiet > silence && !talk.alive_asked {
            talk.alive_asked = true;
            talk.ask(REGISTRY, "info", None, Asked::Life);
        }
        let (Some((_, name)), false) = (&talk.server, talk.registered.is_some()) else {
            return None;
        };
        if talk.token_sent {
            if talk.began.elapsed() > token {
                self.without_token = true;
                return Some(End::Again);
            }
        } else if !talk.waiting_told && talk.began.elapsed() > enable {
            talk.waiting_told = true;
            self.desk.way.tell(News::Waiting {
                server: name.clone(),
            });
        }
        None
    }

    fn hear(&mut self, talk: &mut Talk, message: Message) -> Option<End> {
        if message.verb == Verb::Request {
            talk.answer(&message);
            return None;
        }
        let about = talk.asked.remove(&message.request)?;
        let end = self.answered(talk, &about, &message);
        let over =
            matches!(about, Asked::Queue(key) if talk.queue.as_ref().is_none_or(|q| q.2 != key));
        if message.verb == Verb::Continue && !over {
            talk.asked.insert(message.request, about);
        }
        end
    }

    fn answered(&mut self, talk: &mut Talk, about: &Asked, message: &Message) -> Option<End> {
        let good = message.name == "Success";
        match about {
            Asked::Info => return self.met(talk, message.json()),
            Asked::Register if message.name == "Registered" => {
                self.registered(talk, message.json());
            }
            Asked::Register if talk.token_sent => {
                self.without_token = true;
                return Some(End::Again);
            }
            Asked::Register => {
                let why = message.json()["message"].as_str();
                let why = clean(why.unwrap_or(&message.name));
                self.desk.way.tell(News::Refused(why));
                return Some(End::Later);
            }
            Asked::Zones if message.verb == Verb::Continue => {
                talk.subscribed = true;
                talk.zones.hear(&message.name, message.json());
                self.desk.way.tell(News::Zones(talk.zones.clone()));
            }
            // The subscription is over, and with it all that is to show.
            Asked::Zones => {
                self.desk.way.tell(News::Lost);
                return Some(End::Later);
            }
            Asked::Picture(key, side, ask) => {
                let picture = match &message.body {
                    Body::Bytes(picture) if good => Some(picture.clone()),
                    _ => None,
                };
                let (key, side, ask) = (key.clone(), *side, *ask);
                self.desk.way.tell(News::Picture {
                    key,
                    side,
                    ask,
                    picture,
                });
            }
            // Nobody may wait for it any more.
            Asked::Call(answer) if good => drop(answer.send(message.json().clone())),
            Asked::Call(_) => {}
            Asked::Queue(key) => {
                let (ask, zone, _) = talk.queue.clone().filter(|q| q.2 == *key)?;
                if message.name == "Subscribed" {
                    let items = Some(queue::items(message.json()));
                    self.desk.way.tell(News::Queue { ask, items });
                } else if message.verb == Verb::Continue {
                    // What a change looks like is nowhere written. The whole is told to whoever asks anew.
                    talk.tell_queue(ask, zone);
                } else {
                    talk.queue = None;
                    self.desk.way.tell(News::Queue { ask, items: None });
                }
            }
            Asked::Moved(ask) => {
                let ask = *ask;
                self.desk.way.tell(News::Moved { ask, done: good });
                if !good {
                    self.desk.way.tell(News::Failed);
                }
            }
            Asked::Volume(ask) => {
                let ask = *ask;
                self.desk.way.tell(News::Volume { ask, done: good });
                if !good {
                    self.desk.way.tell(News::Failed);
                }
            }
            Asked::Action if !good => self.desk.way.tell(News::Failed),
            Asked::Action | Asked::Life => {}
        }
        None
    }

    /// The server said who it is.
    fn met(&mut self, talk: &mut Talk, info: &Value) -> Option<End> {
        let id = info["core_id"].as_str().unwrap_or_default().to_string();
        let name = clean(info["display_name"].as_str().unwrap_or_default());
        let another = self.desk.kept.server.as_ref().is_some_and(|w| *w != id) && !id.is_empty();
        if id.is_empty() || another {
            // Its address belongs to something else today.
            self.desk.kept.at = None;
            return Some(if another { End::Again } else { End::Later });
        }
        let mut me = json!({
            "extension_id": EXTENSION,
            "display_name": "FinalTools",
            "display_version": env!("CARGO_PKG_VERSION"),
            "publisher": "FinalTools",
            // It has to be there, and may be empty.
            "email": "",
            "website": WEBSITE,
            "required_services": [TRANSPORT, IMAGE, browse::SERVICE],
            "optional_services": [],
            "provided_services": [PAIRING, PING],
        });
        if let (Some(token), false) = (self.desk.kept.tokens.get(&id), self.without_token) {
            me["token"] = json!(token);
            talk.token_sent = true;
        }
        self.without_token = false;
        talk.server = Some((id, name));
        talk.began = Instant::now();
        talk.ask(REGISTRY, "register", Some(me), Asked::Register);
        None
    }

    /// This computer becomes a speaker of the server there, or stops being one, as the person wants.
    fn be_speaker(&mut self, of: Option<IpAddr>) {
        if !self.stays {
            return;
        }
        let of = of.filter(|_| self.desk.kept.here.on);
        let Some(of) = of else {
            self.speaker = None;
            return self.desk.way.tell(News::Here(None));
        };
        if self.speaker.as_ref().is_some_and(|s| s.of == of) {
            return;
        }
        // The one before goes first: the server takes the two for the same.
        self.speaker = None;
        let id = self.desk.kept.here.id.unwrap_or_else(|| {
            let id = here::new_id();
            self.desk.kept.here.id = Some(id);
            self.desk.save_or_warn();
            id
        });
        self.desk.way.tell(News::Here(Some(here::Standing::Asks)));
        let (number, back) = (random() as u64, self.back.clone());
        let on = move |standing| drop(back.send(Input::Here(number, standing)));
        self.speaker = Some(Speaker {
            number,
            of,
            here: here::start(of, id, here::name(), self.desk.far.clone(), on),
        });
    }

    fn speaks(&mut self, from: u64, standing: here::Standing) {
        if self.speaker.as_ref().is_some_and(|s| s.number == from) {
            self.desk.way.tell(News::Here(Some(standing)));
        }
    }

    fn registered(&mut self, talk: &mut Talk, body: &Value) {
        if let (Some(token), Some((id, _))) = (body["token"].as_str(), &talk.server) {
            self.desk.kept.tokens.insert(id.clone(), token.into());
            self.desk.kept.server = Some(id.clone());
            self.desk.kept.at = Some(talk.at);
            self.typed = None;
            self.desk.save_or_warn();
        }
        self.tries = 0;
        self.be_speaker(Some(talk.at.ip()));
        if talk.registered.replace(Instant::now()).is_none() {
            talk.ask(
                TRANSPORT,
                "subscribe_zones",
                Some(json!({"subscription_key": 0})),
                Asked::Zones,
            );
        }
    }
}

impl Talk {
    fn send(&self, message: &Message) {
        // One that cannot be sent ended the connection, which the listening thread tells.
        let _ = self.sender.send(&message.encode());
    }

    fn ask(&mut self, service: &str, method: &str, body: Option<Value>, about: Asked) {
        let name = format!("{service}/{method}");
        self.send(&Message::new(Verb::Request, &name, self.requests, body));
        self.asked.insert(self.requests, about);
        self.requests += 1;
    }

    /// Ends the subscription there is.
    fn leave_queue(&mut self) {
        if let Some((.., key)) = self.queue.take() {
            let body = json!({"subscription_key": key});
            self.ask(TRANSPORT, "unsubscribe_queue", Some(body), Asked::Life);
        }
    }

    fn tell_queue(&mut self, ask: u64, zone: String) {
        self.leave_queue();
        // Not the key of the zones.
        self.queues += 1;
        let (key, body) = (self.queues, queue::subscribe(&zone, self.queues));
        self.queue = Some((ask, zone, key));
        self.ask(TRANSPORT, "subscribe_queue", Some(body), Asked::Queue(key));
    }

    /// The server asks: whether we are there, and which server we belong to, which is the one we are connected to.
    fn answer(&self, request: &Message) {
        let paired = || Some(json!({"paired_core_id": self.server.as_ref().map(|s| &s.0)}));
        let (service, method) = request.name.split_once('/').unwrap_or_default();
        let (verb, outcome, body) = match (service, method) {
            (PING, "ping") | (PAIRING, "pair") => (Verb::Complete, "Success", None),
            (PAIRING, "get_pairing") => (Verb::Complete, "Success", paired()),
            (PAIRING, "subscribe_pairing") => (Verb::Continue, "Subscribed", paired()),
            (PAIRING, "unsubscribe_pairing") => (Verb::Complete, "Unsubscribed", None),
            _ => {
                let error = json!({"error": format!("unknown request: {}", request.name)});
                (Verb::Complete, "InvalidRequest", Some(error))
            }
        };
        self.send(&Message::new(verb, outcome, request.request, body));
    }

    /// Does an order that is for the server; gives any other back.
    fn does(&mut self, order: Order) -> Option<Order> {
        let (service, method, body, about) = match order {
            Order::Press { by, .. } if self.registered.is_none() || Instant::now() > by => {
                return Some(order);
            }
            Order::Control { zone, what } | Order::Press { zone, what, .. } => {
                let body = json!({"zone_or_output_id": zone, "control": what});
                (TRANSPORT, "control", body, Asked::Action)
            }
            Order::Setting { zone, name, to } => {
                let body = json!({"zone_or_output_id": zone, name: to});
                (TRANSPORT, "change_settings", body, Asked::Action)
            }
            Order::Seek { zone, to } => {
                let body = json!({"zone_or_output_id": zone, "how": "absolute", "seconds": to});
                (TRANSPORT, "seek", body, Asked::Action)
            }
            Order::PlayFrom { zone, item } => {
                let body = json!({"zone_or_output_id": zone, "queue_item_id": item});
                (TRANSPORT, "play_from_here", body, Asked::Action)
            }
            Order::Queue { zone, ask } => {
                if self.registered.is_some() {
                    self.tell_queue(ask, zone);
                }
                return None;
            }
            Order::Unqueue => {
                self.leave_queue();
                return None;
            }
            Order::Group(outputs) => {
                let body = json!({"output_ids": outputs});
                (TRANSPORT, "group_outputs", body, Asked::Action)
            }
            Order::Ungroup(output) => {
                let body = json!({"output_ids": [output]});
                (TRANSPORT, "ungroup_outputs", body, Asked::Action)
            }
            Order::Transfer { from, to, ask } => {
                let body = json!({"from_zone_or_output_id": from, "to_zone_or_output_id": to});
                (TRANSPORT, "transfer_zone", body, Asked::Moved(ask))
            }
            Order::Sleep { output, on } => {
                let method = if on { "standby" } else { "convenience_switch" };
                (
                    TRANSPORT,
                    method,
                    json!({"output_id": output}),
                    Asked::Action,
                )
            }
            Order::Volume { output, to, ask } => {
                let body = json!({"output_id": output, "how": "absolute", "value": to});
                (TRANSPORT, "change_volume", body, Asked::Volume(ask))
            }
            Order::Nudge { output, up } => {
                let value = if up { 1 } else { -1 };
                let body = json!({"output_id": output, "how": "relative", "value": value});
                (TRANSPORT, "change_volume", body, Asked::Action)
            }
            Order::Mute { output, on } => {
                let how = if on { "mute" } else { "unmute" };
                (
                    TRANSPORT,
                    "mute",
                    json!({"output_id": output, "how": how}),
                    Asked::Action,
                )
            }
            Order::Picture { key, side, ask } => {
                let body = image(&key, side.pixels());
                (IMAGE, "get_image", body, Asked::Picture(key, side, ask))
            }
            other => return Some(other),
        };
        if self.registered.is_some() {
            self.ask(service, method, Some(body), about);
        }
        None
    }
}

/// Without the measures it would be the whole picture.
fn image(key: &str, side: u32) -> Value {
    json!({
        "image_key": key, "scale": "fit", "width": side, "height": side, "format": "image/jpeg",
    })
}

/// The address as typed, with or without a port.
fn resolve(typed: &str) -> Option<SocketAddr> {
    let first = |found: std::io::Result<std::vec::IntoIter<SocketAddr>>| {
        // An IPv4 address comes first in this order, and is where a Roon Server listens.
        found.ok()?.min()
    };
    first(typed.to_socket_addrs()).or_else(|| first((typed, USUAL_PORT).to_socket_addrs()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{zone, Core, Guest, ID, TOKEN};
    use std::sync::mpsc::channel;
    use std::thread::JoinHandle;

    const SOON: Duration = Duration::from_secs(10);
    const HASTY: Patience = Patience {
        rest: Duration::from_millis(50),
        long: Duration::from_millis(200),
        enable: Duration::from_millis(100),
        token: Duration::from_millis(1500),
        silence: Duration::from_secs(30),
    };

    enum Said {
        News(News),
        Saved(Kept),
    }

    struct Test {
        said: Sender<Said>,
        /// What answers on this network.
        servers: Vec<Server>,
    }

    impl Way for Test {
        fn tell(&mut self, news: News) {
            let _ = self.said.send(Said::News(news));
        }
        fn save(&mut self, kept: &Kept) -> bool {
            let _ = self.said.send(Said::Saved(kept.clone()));
            // One output that never can be.
            kept.shown.as_deref() != Some("unsaved")
        }
        fn keys(&mut self, keys: &Keys) -> Vec<Press> {
            // The one for the next song is another program's.
            let next = !keys.next.is_empty();
            next.then_some(Press::Next).into_iter().collect()
        }
        fn find(&mut self, _: Option<&str>) -> Vec<Server> {
            self.servers.clone()
        }
    }

    struct Running {
        orders: Sender<Input>,
        said: Receiver<Said>,
        thread: JoinHandle<()>,
    }

    fn run(servers: &[Server], kept: Kept, patience: Patience) -> Running {
        run_as(false, servers, kept, patience)
    }

    fn run_as(stays: bool, servers: &[Server], kept: Kept, patience: Patience) -> Running {
        let (orders, inputs) = channel();
        let (say, said) = channel();
        let way = Test {
            said: say,
            servers: servers.into(),
        };
        let mut desk = Desk::new(way, kept);
        desk.keys(None);
        let mut link = Link::new(desk, patience, orders.clone(), inputs);
        link.stays = stays;
        let thread = std::thread::spawn(move || drop(link.work()));
        Running {
            orders,
            said,
            thread,
        }
    }

    impl Running {
        fn order(&self, order: Order) {
            self.orders.send(Input::Order(order)).unwrap();
        }

        /// The first thing it says that `is` one waited for.
        fn until<T>(&self, is: impl Fn(Said) -> Option<T>) -> T {
            let by = Instant::now() + SOON;
            loop {
                let left = by.saturating_duration_since(Instant::now());
                if let Some(found) = is(self.said.recv_timeout(left).expect("it says so")) {
                    return found;
                }
            }
        }

        fn news(&self, news: News) {
            self.until(|s| matches!(s, Said::News(n) if n == news).then_some(()));
        }

        fn saved(&self) -> Kept {
            self.until(|s| {
                if let Said::Saved(kept) = s {
                    Some(kept)
                } else {
                    None
                }
            })
        }

        fn zones(&self) -> Zones {
            self.until(|s| {
                if let Said::News(News::Zones(z)) = s {
                    Some(z)
                } else {
                    None
                }
            })
        }

        fn stop(self, mut guest: Guest) {
            self.order(Order::Stop);
            self.thread.join().unwrap();
            // What was on its way, and then the end.
            while guest.next().is_some() {}
        }
    }

    fn server(id: &str, core: &Core) -> Server {
        Server {
            id: id.into(),
            name: id.into(),
            at: core.at(),
        }
    }

    fn known(core: &Core) -> Kept {
        Kept {
            server: Some(ID.into()),
            at: Some(core.at()),
            tokens: [(ID.into(), TOKEN.into())].into(),
            output: None,
            saved: 1,
            ..Kept::default()
        }
    }

    #[test]
    fn this_computer_is_a_speaker_when_the_person_wants_that() {
        let core = Core::new();
        let on = |s| match s {
            Said::News(News::Here(standing)) => Some(standing),
            _ => None,
        };
        let run = run_as(true, &[], known(&core), HASTY);
        let (mut guest, register) = core.guest();
        guest.registered(&register);
        assert_eq!(run.until(on), None, "nobody asked for it");
        run.order(Order::Here(true));
        let id = run.until(|s| match s {
            Said::Saved(kept) if kept.here.on => kept.here.id,
            _ => None,
        });
        assert_eq!(id[0] & 3, 2, "its own, and of one device");
        assert_eq!(run.until(on), Some(here::Standing::Asks));
        run.order(Order::Here(false));
        let kept = run.until(|s| match s {
            Said::Saved(kept) if !kept.here.on => Some(kept),
            _ => None,
        });
        assert_eq!(kept.here.id, Some(id), "Roon knows it by that");
        while run.until(on).is_some() {}
        run.stop(guest);
        // The next time it is one at once, as the same; but not for a single hotkey.
        let mut kept = known(&core);
        (kept.here.on, kept.here.id) = (true, Some(id));
        for stays in [true, false] {
            let run = run_as(stays, &[], kept.clone(), HASTY);
            let (mut guest, register) = core.guest();
            guest.registered(&register);
            let first = run.until(|s| match s {
                Said::News(News::Here(standing)) => Some(standing),
                Said::Saved(_) if !stays => Some(None),
                _ => None,
            });
            assert_eq!(first, stays.then_some(here::Standing::Asks));
            run.stop(guest);
        }
    }

    /// An address nobody listens at. Not a port that was free a moment ago: another test may have it by now.
    fn nobody() -> SocketAddr {
        ([127, 0, 0, 1], 1).into()
    }

    #[test]
    fn the_first_time_it_waits_for_the_person_and_keeps_the_token() {
        let core = Core::new();
        let run = run(&[server(ID, &core)], Kept::default(), HASTY);
        let (mut guest, register) = core.guest();
        let me = register.json();
        assert_eq!(me["extension_id"], "com.finalseries.finaltools.roon");
        assert_eq!(me["email"], "");
        assert!(me.get("token").is_none());
        run.news(News::Waiting {
            server: "书房".into(),
        });
        guest.registered(&register);
        let kept = run.saved();
        assert_eq!(kept, known(&core));
        let zones = guest.asked("com.roonlabs.transport:2/subscribe_zones");
        guest.go_on(
            &zones,
            "Subscribed",
            json!({"zones": [zone(1, "playing", "A", 30)]}),
        );
        assert_eq!(run.zones().all.len(), 1);
        guest.go_on(&zones, "Changed", json!({"zones_removed": ["z1"]}));
        assert_eq!(run.zones(), Zones::default());
        run.stop(guest);
    }

    #[test]
    fn the_server_used_last_is_reached_without_a_look() {
        let core = Core::new();
        let run = run(&[], known(&core), HASTY);
        let (mut guest, register) = core.guest();
        assert_eq!(register.json()["token"], TOKEN);
        guest.registered(&register);
        // Gone, and there again: at once the same way.
        drop(guest);
        run.news(News::Lost);
        let (guest, _) = core.listener(json!([]));
        assert_eq!(run.zones(), Zones::default());
        run.stop(guest);
    }

    #[test]
    fn a_server_that_moved_is_found_again() {
        let core = Core::new();
        let elsewhere = Kept {
            at: Some(nobody()),
            ..known(&core)
        };
        let run = run(
            &[server("another", &core), server(ID, &core)],
            elsewhere,
            HASTY,
        );
        let (mut guest, register) = core.guest();
        assert_eq!(register.json()["token"], TOKEN);
        guest.registered(&register);
        assert_eq!(run.saved().at, Some(core.at()));
        run.stop(guest);
    }

    #[test]
    fn a_token_that_is_passed_over_is_left_out() {
        for silent in [true, false] {
            let core = Core::new();
            let run = run(&[], known(&core), HASTY);
            let (mut guest, register) = core.guest();
            assert_eq!(register.json()["token"], TOKEN);
            if !silent {
                guest.complete(&register, "InvalidToken", None);
            }
            let (guest, register) = core.guest();
            assert!(register.json().get("token").is_none());
            run.news(News::Waiting {
                server: "书房".into(),
            });
            run.stop(guest);
        }
    }

    #[test]
    fn a_refusal_is_told() {
        let core = Core::new();
        let run = run(&[server(ID, &core)], Kept::default(), HASTY);
        let (mut guest, register) = core.guest();
        guest.complete(
            &register,
            "InvalidRequest",
            Some(json!({"message": "no\n"})),
        );
        run.news(News::Refused("no".into()));
        let (guest, _) = core.guest();
        run.stop(guest);
    }

    #[test]
    fn with_several_servers_the_person_chooses() {
        let core = Core::new();
        let servers = [server(ID, &core), server("b", &core)];
        let run = run(&servers, Kept::default(), HASTY);
        let sorted = vec![servers[1].clone(), servers[0].clone()];
        run.news(News::Found {
            servers: sorted.clone(),
            failed: None,
        });
        run.order(Order::Choose(servers[0].clone()));
        let (guest, _) = core.listener(json!([]));
        assert_eq!(run.saved().server.unwrap(), ID);
        run.zones();
        run.order(Order::Leave);
        run.news(News::Found {
            servers: sorted,
            failed: None,
        });
        drop(guest);
        run.order(Order::Stop);
        run.thread.join().unwrap();
    }

    #[test]
    fn a_server_that_was_left_is_not_taken_again_unasked() {
        let core = Core::new();
        let only = server(ID, &core);
        let run = run(std::slice::from_ref(&only), Kept::default(), HASTY);
        let (guest, _) = core.listener(json!([]));
        run.zones();
        run.order(Order::Leave);
        drop(guest);
        // Not the first time it looks, nor the second.
        for _ in 0..2 {
            run.news(News::Found {
                servers: vec![only.clone()],
                failed: None,
            });
        }
        run.order(Order::Choose(only));
        let (guest, _) = core.listener(json!([]));
        run.zones();
        run.stop(guest);
    }

    #[test]
    fn a_server_that_pings_but_tells_no_zones_is_left() {
        let core = Core::new();
        let run = run(&[], known(&core), HASTY);
        let (mut guest, register) = core.guest();
        guest.registered(&register);
        guest.asked("com.roonlabs.transport:2/subscribe_zones");
        let began = Instant::now();
        for number in 0.. {
            guest.send(Message::new(
                Verb::Request,
                "com.roonlabs.ping:1/ping",
                number,
                None,
            ));
            if guest.next().is_none() {
                break;
            }
            assert!(began.elapsed() < SOON);
            std::thread::sleep(Duration::from_millis(50));
        }
        run.news(News::Lost);
        let (guest, _) = core.guest();
        run.stop(guest);
    }

    #[test]
    fn a_typed_address_is_tried_and_told_when_it_fails() {
        let core = Core::new();
        let run = run(&[], Kept::default(), HASTY);
        run.news(News::Found {
            servers: vec![],
            failed: None,
        });
        let wrong = nobody().to_string();
        run.order(Order::Address(wrong.clone()));
        run.news(News::Found {
            servers: vec![],
            failed: Some(wrong),
        });
        run.order(Order::Address(core.at().to_string()));
        let (guest, _) = core.listener(json!([]));
        assert_eq!(run.saved(), known(&core));
        run.stop(guest);
    }

    #[test]
    fn an_address_needs_no_port() {
        let at = |typed| resolve(typed).map(|a| a.to_string());
        assert_eq!(at("10.0.0.7").unwrap(), "10.0.0.7:9330");
        assert_eq!(at("10.0.0.7:9331").unwrap(), "10.0.0.7:9331");
        assert_eq!(at("10.0.0.7:x"), None);
    }

    #[test]
    fn orders_are_requests_and_a_failure_is_told() {
        let core = Core::new();
        let run = run(&[], known(&core), HASTY);
        let (mut guest, _) = core.listener(json!([]));
        run.zones();
        let output = || "o1".to_string();
        let orders = [
            (
                Order::Control {
                    zone: "z1".into(),
                    what: "pause",
                },
                "control",
                json!({"zone_or_output_id": "z1", "control": "pause"}),
            ),
            (
                Order::Setting {
                    zone: "z1".into(),
                    name: "loop",
                    to: json!("loop_one"),
                },
                "change_settings",
                json!({"zone_or_output_id": "z1", "loop": "loop_one"}),
            ),
            (
                Order::Seek {
                    zone: "z1".into(),
                    to: 90,
                },
                "seek",
                json!({"zone_or_output_id": "z1", "how": "absolute", "seconds": 90}),
            ),
            (
                Order::PlayFrom {
                    zone: "z1".into(),
                    item: 7,
                },
                "play_from_here",
                json!({"zone_or_output_id": "z1", "queue_item_id": 7}),
            ),
            (
                Order::Group(vec![output(), "o2".into()]),
                "group_outputs",
                json!({"output_ids": ["o1", "o2"]}),
            ),
            (
                Order::Ungroup(output()),
                "ungroup_outputs",
                json!({"output_ids": ["o1"]}),
            ),
            (
                Order::Sleep {
                    output: output(),
                    on: true,
                },
                "standby",
                json!({"output_id": "o1"}),
            ),
            (
                Order::Sleep {
                    output: output(),
                    on: false,
                },
                "convenience_switch",
                json!({"output_id": "o1"}),
            ),
            (
                Order::Nudge {
                    output: output(),
                    up: false,
                },
                "change_volume",
                json!({"output_id": "o1", "how": "relative", "value": -1}),
            ),
            (
                Order::Mute {
                    output: output(),
                    on: true,
                },
                "mute",
                json!({"output_id": "o1", "how": "mute"}),
            ),
        ];
        for (order, method, body) in orders {
            run.order(order);
            let request = guest.asked(&format!("com.roonlabs.transport:2/{method}"));
            assert_eq!(*request.json(), body);
            guest.complete(&request, "Success", None);
        }
        for (ask, done) in [(1, true), (2, false)] {
            let (output, to) = (output(), -23.5);
            run.order(Order::Volume { output, to, ask });
            let request = guest.asked("com.roonlabs.transport:2/change_volume");
            let body = json!({"output_id": "o1", "how": "absolute", "value": -23.5});
            assert_eq!(*request.json(), body);
            guest.complete(&request, if done { "Success" } else { "NotAllowed" }, None);
            run.news(News::Volume { ask, done });
        }
        run.news(News::Failed);
        run.order(Order::Control {
            zone: "z1".into(),
            what: "next",
        });
        let request = guest.next().unwrap();
        guest.complete(&request, "NotAllowed", None);
        run.news(News::Failed);
        // A press that lay here too long is told and not sent: the next request is the other one.
        let now = Instant::now();
        for (what, by) in [("next", now), ("previous", now + 100 * SOON)] {
            let zone = "z1".into();
            run.order(Order::Press { zone, what, by });
        }
        run.news(News::Failed);
        let request = guest.asked("com.roonlabs.transport:2/control");
        assert_eq!(request.json()["control"], "previous");
        for (picture, name) in [(Some(b"jpeg".to_vec()), "Success"), (None, "NotFound")] {
            for (side, pixels) in [(Side::Large, 512), (Side::Small, 144)] {
                let key = "k".to_string();
                run.order(Order::Picture {
                    key: key.clone(),
                    side,
                    ask: 7,
                });
                let request = guest.asked("com.roonlabs.image:1/get_image");
                let asked = request.json();
                assert_eq!(
                    (&asked["scale"], &asked["width"]),
                    (&json!("fit"), &json!(pixels))
                );
                match &picture {
                    Some(bytes) => guest.picture(&request, bytes),
                    None => guest.complete(&request, name, None),
                }
                let picture = picture.clone();
                run.news(News::Picture {
                    key,
                    side,
                    ask: 7,
                    picture,
                });
            }
        }
        run.stop(guest);
    }

    #[test]
    fn a_queue_is_told_whole_each_time_until_another_is() {
        let core = Core::new();
        let run = run(&[], known(&core), HASTY);
        let (mut guest, _) = core.listener(json!([]));
        run.zones();
        let items = |id: u64| json!({"items": [{"queue_item_id": id}]});
        let told = |ask, body: Option<Value>| {
            let items = body.map(|b| queue::items(&b));
            run.news(News::Queue { ask, items });
        };
        let subscribed = |guest: &mut Guest, zone: &str| {
            let request = guest.asked("com.roonlabs.transport:2/subscribe_queue");
            assert_eq!(request.json()["zone_or_output_id"], zone);
            request
        };
        let left = |guest: &mut Guest, of: &Message| {
            let request = guest.asked("com.roonlabs.transport:2/unsubscribe_queue");
            assert_eq!(
                request.json()["subscription_key"],
                of.json()["subscription_key"]
            );
            guest.complete(&request, "Success", None);
        };
        let queue = |zone: &str, ask| {
            let zone = zone.into();
            run.order(Order::Queue { zone, ask });
        };
        queue("z1", 1);
        let first = subscribed(&mut guest, "z1");
        guest.go_on(&first, "Subscribed", items(1));
        told(1, Some(items(1)));
        guest.go_on(&first, "Changed", json!({"whatever": 1}));
        left(&mut guest, &first);
        let second = subscribed(&mut guest, "z1");
        assert_ne!(
            first.json()["subscription_key"],
            second.json()["subscription_key"]
        );
        // Late news of the one that was left are none.
        guest.go_on(&first, "Changed", json!({}));
        guest.go_on(&second, "Subscribed", items(2));
        told(1, Some(items(2)));
        queue("z2", 2);
        left(&mut guest, &second);
        let third = subscribed(&mut guest, "z2");
        guest.complete(&third, "ZoneNotFound", None);
        told(2, None);
        queue("z3", 3);
        let fourth = subscribed(&mut guest, "z3");
        run.order(Order::Unqueue);
        left(&mut guest, &fourth);
        run.order(Order::Unqueue);
        for (ends, news) in [
            ("Success", News::Moved { ask: 7, done: true }),
            ("ZoneNotFound", News::Failed),
        ] {
            let (from, to) = ("o1".into(), "o2".into());
            let ask = 7;
            run.order(Order::Transfer { from, to, ask });
            let request = guest.asked("com.roonlabs.transport:2/transfer_zone");
            let body = json!({"from_zone_or_output_id": "o1", "to_zone_or_output_id": "o2"});
            assert_eq!(*request.json(), body);
            guest.complete(&request, ends, None);
            run.news(news);
        }
        // The hotkeys are remembered, and it is told which of them do not work.
        let next = "Ctrl+Alt+N".into();
        let keys = Keys {
            next,
            ..Keys::default()
        };
        run.order(Order::Keys(keys.clone()));
        assert_eq!(run.saved().keys, keys);
        let taken = vec![Press::Next];
        let kept = Some(true);
        run.news(News::Keys { keys, taken, kept });
        // The same zone is not saved again.
        for shown in ["o1", "o1", "o2"] {
            run.order(Order::Shown(shown.into()));
        }
        let saved = [run.saved(), run.saved()].map(|k| (k.shown.unwrap(), k.output));
        assert_eq!(saved, [("o1".into(), None), ("o2".into(), None)]);
        run.order(Order::Shown("unsaved".into()));
        let failed = run.saved().saved;
        run.news(News::Unkept);
        run.order(Order::Look(Look::default()));
        assert_eq!(run.saved().saved, failed + 1);
        run.news(News::Unkept);
        // Tried once more at the end.
        run.order(Order::Stop);
        assert_eq!(run.saved().saved, failed + 2);
        run.thread.join().unwrap();
        while guest.next().is_some() {}
    }

    #[test]
    fn a_call_is_answered_or_its_end_is_dropped() {
        let core = Core::new();
        let run = run(&[], known(&core), HASTY);
        let (mut guest, _) = core.listener(json!([]));
        run.zones();
        let call = || {
            let (answer, answered) = channel();
            let (method, body) = ("browse", json!({"a": 1}));
            let input = Input::Call {
                method,
                body,
                answer,
                opening: None,
            };
            run.orders.send(input).unwrap();
            answered
        };
        let mut asked = || {
            let answered = call();
            let request = guest.asked("com.roonlabs.browse:1/browse");
            assert_eq!(*request.json(), json!({"a": 1}));
            (answered, request)
        };
        let ((first, one), (second, two), (third, _)) = (asked(), asked(), asked());
        guest.complete(&two, "InvalidItemKey", None);
        guest.complete(&one, "Success", Some(json!({"b": 2})));
        assert_eq!(first.recv_timeout(SOON), Ok(json!({"b": 2})));
        assert_eq!(
            second.recv_timeout(SOON),
            Err(RecvTimeoutError::Disconnected)
        );
        // The connection ends before the answer, and there is none yet for the next one.
        drop(guest);
        assert_eq!(
            third.recv_timeout(SOON),
            Err(RecvTimeoutError::Disconnected)
        );
        run.news(News::Lost);
        let early = call();
        let (guest, _) = core.guest();
        assert_eq!(
            early.recv_timeout(SOON),
            Err(RecvTimeoutError::Disconnected)
        );
        run.stop(guest);
    }

    #[test]
    fn the_servers_own_requests_are_answered() {
        let core = Core::new();
        let run = run(&[], known(&core), HASTY);
        let (mut guest, zones) = core.listener(json!([]));
        assert_eq!(run.zones(), Zones::default());
        let paired = json!({"paired_core_id": ID});
        // The last request collides with our pending subscription.
        assert_eq!(zones.request, 2);
        let requests = [
            ("com.roonlabs.ping:1/ping", "Success", Value::Null),
            (
                "com.roonlabs.pairing:1/get_pairing",
                "Success",
                paired.clone(),
            ),
            (
                "com.roonlabs.pairing:1/subscribe_pairing",
                "Subscribed",
                paired,
            ),
        ];
        for (number, (name, outcome, body)) in requests.into_iter().enumerate() {
            guest.send(Message::new(Verb::Request, name, number as u64, None));
            let answer = guest.next().unwrap();
            assert_eq!(
                (answer.name.as_str(), answer.request),
                (outcome, number as u64)
            );
            assert_eq!(*answer.json(), body);
        }
        guest.send(Message::new(Verb::Request, "other:1/thing", 9, None));
        assert_eq!(guest.next().unwrap().name, "InvalidRequest");
        guest.go_on(
            &zones,
            "Changed",
            json!({"zones_added": [zone(1, "playing", "A", 30)]}),
        );
        assert_eq!(run.zones().all.len(), 1);
        run.stop(guest);
    }

    #[test]
    fn a_silent_server_is_asked_and_then_given_up() {
        let core = Core::new();
        let patience = Patience {
            silence: Duration::from_secs(1),
            ..HASTY
        };
        let run = run(&[], known(&core), patience);
        let (mut guest, _) = core.listener(json!([]));
        run.zones();
        let life = guest.asked("com.roonlabs.registry:1/info");
        guest.complete(&life, "Success", None);
        guest.asked("com.roonlabs.registry:1/info");
        run.news(News::Lost);
        let (guest, _) = core.guest();
        run.stop(guest);
    }
}
