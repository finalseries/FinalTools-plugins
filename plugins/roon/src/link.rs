//! The one thread that speaks with the Roon Server: it finds the server, connects, registers this extension, listens to
//! the zones and does what the person asks. Whatever breaks, it starts over, until it is told to stop.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::browse::{self, Heard, Page, Step};
use crate::kept::Kept;
use crate::keys::{Keys, Press};
use crate::moo::{Body, Message, Verb};
use crate::queue::{self, Queued};
use crate::socket;
use crate::sood::Server;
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
/// A cover's sides in pixels: twice the height the panel draws it with, for a screen at 200 %.
const COVER: u32 = 320;
/// And those of one in a list.
const THUMB: u32 = 96;

/// What the person, or the panel for them, wants.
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
    /// A step of a search. What it has to play it plays on `output`.
    Browse {
        output: String,
        step: Step,
        ask: u64,
    },
    /// The items from this one on of the list at this level.
    More {
        level: u64,
        from: usize,
        ask: u64,
    },
    Cover(String),
    /// A small one.
    Thumb {
        key: String,
        ask: u64,
    },
    /// Remember the zone of this output.
    Keep(String),
    /// The zone of this output is shown.
    Shown(String),
    /// These hotkeys from now on.
    Keys(Keys),
    Choose(Server),
    /// A server's address as typed.
    Address(String),
    /// Leave this server and look at which there are.
    Leave,
    Stop,
}

/// What there is to show.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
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
    Cover {
        key: String,
        picture: Option<Vec<u8>>,
    },
    /// The answer to an [`Order::Thumb`].
    Thumb {
        ask: u64,
        picture: Option<Vec<u8>>,
    },
    /// What an [`Order::Queue`] is about, each time it is another. None when there is no telling.
    Queue {
        ask: u64,
        items: Option<Vec<Queued>>,
    },
    /// An [`Order::Transfer`] was done.
    Moved {
        ask: u64,
    },
    /// The hotkeys there are, and which of them another program has.
    Keys {
        keys: Keys,
        taken: Vec<Press>,
        /// Whether they are remembered: none when they are the ones from before.
        kept: Option<bool>,
    },
    /// The hotkeys are for the zone from before again, once the process starts anew.
    Unkept,
    /// The server did not do something that was asked.
    Failed,
    /// The answer to an [`Order::Volume`].
    Volume {
        ask: u64,
        done: bool,
    },
    /// What became of an [`Order::Browse`] or an [`Order::More`]. Nothing for one that another came after.
    Browse {
        ask: u64,
        heard: Heard,
    },
    Lost,
}

pub enum Input {
    Order(Order),
    /// From the thread that listens to connection `.0`: a message, or none at its end.
    Heard(u64, Option<Vec<u8>>),
}

/// How long to wait for what. Shorter in tests.
#[derive(Clone, Copy)]
pub struct Patience {
    /// Between two attempts.
    pub rest: Duration,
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

pub struct Link<W> {
    way: W,
    inputs: Receiver<Input>,
    /// For the threads that listen.
    back: Sender<Input>,
    patience: Patience,
    kept: Kept,
    /// The last save went wrong. It is tried once more at the end.
    unsaved: bool,
    /// The address the person typed, while it is not known to be right.
    typed: Option<String>,
    /// The person left a server: the next one is theirs to name, also when only one answers.
    choosing: bool,
    /// Leave the token out of the next registration.
    without_token: bool,
    connections: u64,
}

enum End {
    Stop,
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
    Step(u64),
    Load {
        ask: u64,
        from: usize,
    },
    Cover(String),
    Thumb(u64),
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
    browsing: Browsing,
    /// The queue that is told: which order it was, its zone and the key of the subscription.
    queue: Option<(u64, String, u64)>,
    queues: u64,
}

/// The place in what was found, as the server has it.
#[derive(Default)]
struct Browsing {
    /// The last step that was asked for.
    ask: u64,
    output: String,
    /// That step opens something.
    opens: bool,
    level: u64,
    /// The one before the last step.
    before: u64,
    /// The levels under this one that led to one thing only, and were passed through both ways.
    passed: Vec<u64>,
    /// The last of them while the step after it has no answer. If that leads nowhere, this is the place.
    through: Option<Page>,
}

impl Drop for Talk {
    fn drop(&mut self) {
        self.sender.close();
    }
}

impl<W: Way> Link<W> {
    /// `back` leads to `inputs`.
    pub fn new(
        way: W,
        patience: Patience,
        kept: Kept,
        back: Sender<Input>,
        inputs: Receiver<Input>,
    ) -> Link<W> {
        Link {
            way,
            inputs,
            back,
            patience,
            kept,
            unsaved: false,
            typed: None,
            choosing: false,
            without_token: false,
            connections: 0,
        }
    }

    /// Until it is told to stop.
    pub fn work(mut self) {
        self.way.tell(News::Looking);
        self.keys(None);
        loop {
            let end = match self.reach() {
                Ok((at, connection)) => self.talk(at, connection),
                Err(end) => end,
            };
            let end = match end {
                End::Later => self.rest(),
                end => end,
            };
            if let End::Stop = end {
                if self.unsaved {
                    self.save();
                }
                return;
            }
        }
    }

    /// Finds a server and connects: the one used last where it was last, or where it is now, or the only one there is.
    fn reach(&mut self) -> Result<(SocketAddr, (socket::Sender, socket::Receiver)), End> {
        if let Some(typed) = &self.typed {
            self.kept.at = resolve(typed);
        }
        if let Some(at) = self.kept.at {
            if let Ok(connection) = socket::connect(at) {
                return Ok((at, connection));
            }
        }
        let mut servers = self.way.find(self.kept.server.as_deref());
        let wanted = |s: &Server| self.kept.server.as_ref().is_none_or(|id| *id == s.id);
        let mut fitting = servers.iter().filter(|s| wanted(s));
        // Nor is an address that was typed exchanged for another in silence.
        let free = !self.choosing && self.typed.is_none();
        if let (Some(server), None, true) = (fitting.next(), fitting.next(), free) {
            if let Ok(connection) = socket::connect(server.at) {
                return Ok((server.at, connection));
            }
        }
        servers.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        self.way.tell(News::Found {
            servers,
            failed: self.typed.clone(),
        });
        Err(End::Later)
    }

    /// Lets some time go by, unless the person wants something.
    fn rest(&mut self) -> End {
        let by = Instant::now() + self.patience.rest;
        loop {
            match self
                .inputs
                .recv_timeout(by.saturating_duration_since(Instant::now()))
            {
                Ok(Input::Order(order)) => {
                    if let Some(end) = self.order(order) {
                        return end;
                    }
                }
                Ok(Input::Heard(..)) => {}
                Err(RecvTimeoutError::Timeout) => return End::Again,
                Err(RecvTimeoutError::Disconnected) => return End::Stop,
            }
        }
    }

    /// An order about which server, or none of the kind.
    fn order(&mut self, order: Order) -> Option<End> {
        match order {
            Order::Stop => return Some(End::Stop),
            Order::Keep(output) => {
                self.kept.output = Some(output.clone());
                self.kept.shown = Some(output);
                self.save_shown();
                return None;
            }
            Order::Shown(output) => {
                if self.kept.shown.as_ref() != Some(&output) {
                    self.kept.shown = Some(output);
                    self.save_shown();
                }
                return None;
            }
            Order::Keys(keys) => {
                self.kept.keys = keys;
                let kept = self.save();
                self.keys(Some(kept));
                return None;
            }
            Order::Choose(server) => {
                self.choosing = false;
                self.typed = None;
                self.kept.server = Some(server.id);
                self.kept.at = Some(server.at);
            }
            Order::Address(address) => {
                self.choosing = false;
                self.typed = Some(address);
                self.kept.server = None;
            }
            // Too late, or no server.
            Order::Press { .. } => {
                self.way.tell(News::Failed);
                return None;
            }
            Order::Leave => {
                self.choosing = true;
                self.typed = None;
                self.kept.server = None;
                self.kept.at = None;
            }
            _ => return None,
        }
        self.way.tell(News::Looking);
        Some(End::Again)
    }

    fn save(&mut self) -> bool {
        self.kept.saved += 1;
        let saved = self.way.save(&self.kept);
        self.unsaved = !saved;
        saved
    }

    fn save_shown(&mut self) {
        if !self.save() {
            self.way.tell(News::Unkept);
        }
    }

    fn keys(&mut self, kept: Option<bool>) {
        let keys = self.kept.keys.clone();
        let taken = self.way.keys(&keys);
        self.way.tell(News::Keys { keys, taken, kept });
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
            browsing: Browsing::default(),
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
                Ok(Input::Heard(from, _)) if from != number => None,
                Ok(Input::Heard(_, Some(bytes))) => {
                    (talk.heard, talk.alive_asked) = (Instant::now(), false);
                    // One that does not read is passed over.
                    Message::decode(&bytes).and_then(|m| self.hear(&mut talk, m))
                }
                Ok(Input::Heard(_, None)) => {
                    self.way.tell(News::Lost);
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
            self.way.tell(News::Lost);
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
            self.way.tell(News::Waiting {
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
                self.way.tell(News::Refused(why));
                return Some(End::Later);
            }
            Asked::Zones if message.verb == Verb::Continue => {
                talk.subscribed = true;
                talk.zones.hear(&message.name, message.json());
                self.way.tell(News::Zones(talk.zones.clone()));
            }
            // The subscription is over, and with it all that is to show.
            Asked::Zones => {
                self.way.tell(News::Lost);
                return Some(End::Later);
            }
            Asked::Cover(key) => {
                let picture = match &message.body {
                    Body::Bytes(picture) if good => Some(picture.clone()),
                    _ => None,
                };
                self.way.tell(News::Cover {
                    key: key.clone(),
                    picture,
                });
            }
            Asked::Thumb(ask) => {
                let picture = match &message.body {
                    Body::Bytes(picture) if good => Some(picture.clone()),
                    _ => None,
                };
                let ask = *ask;
                self.way.tell(News::Thumb { ask, picture });
            }
            Asked::Queue(key) => {
                let (ask, zone, _) = talk.queue.clone().filter(|q| q.2 == *key)?;
                if message.name == "Subscribed" {
                    let items = Some(queue::items(message.json()));
                    self.way.tell(News::Queue { ask, items });
                } else if message.verb == Verb::Continue {
                    // What a change looks like is nowhere written. The whole is told to whoever asks anew.
                    talk.tell_queue(ask, zone);
                } else {
                    talk.queue = None;
                    self.way.tell(News::Queue { ask, items: None });
                }
            }
            Asked::Moved(ask) if good => self.way.tell(News::Moved { ask: *ask }),
            Asked::Moved(_) => self.way.tell(News::Failed),
            Asked::Volume(ask) => {
                let ask = *ask;
                self.way.tell(News::Volume { ask, done: good });
                if !good {
                    self.way.tell(News::Failed);
                }
            }
            Asked::Step(ask) | Asked::Load { ask, .. } if *ask != talk.browsing.ask => {}
            Asked::Step(ask) => {
                let ask = *ask;
                match browse::answer(good, message.json()) {
                    // The server is there now, whether or not the list can be had.
                    Ok(level) => {
                        let place = &mut talk.browsing;
                        (place.before, place.level) = (place.level, level);
                        place.through = None;
                        place.passed.retain(|l| *l < level);
                        talk.load(level, 0, ask);
                    }
                    Err(heard) => {
                        if let Some(page) = talk.browsing.through.take() {
                            talk.browsing.passed.pop();
                            let heard = Heard::Page(page);
                            self.way.tell(News::Browse { ask, heard });
                        }
                        self.way.tell(News::Browse { ask, heard });
                    }
                }
            }
            Asked::Load { ask, from } => {
                let (ask, from) = (*ask, *from);
                let page = browse::page(message.json(), from).filter(|_| good);
                if let Some(page) = page.as_ref().filter(|_| from == 0) {
                    let place = &mut talk.browsing;
                    let further = place.level > place.before;
                    if let (Some(key), true, true) = (page.only(), place.opens, further) {
                        place.passed.push(place.level);
                        place.through = Some(page.clone());
                        talk.step(&Step::Open(key.clone()));
                        return None;
                    }
                }
                let heard = match page {
                    Some(page) if from == 0 => Heard::Page(page),
                    Some(page) => Heard::More(page),
                    None => Heard::Failed,
                };
                self.way.tell(News::Browse { ask, heard });
            }
            Asked::Action if !good => self.way.tell(News::Failed),
            Asked::Action | Asked::Life => {}
        }
        None
    }

    /// The server said who it is.
    fn met(&mut self, talk: &mut Talk, info: &Value) -> Option<End> {
        let id = info["core_id"].as_str().unwrap_or_default().to_string();
        let name = clean(info["display_name"].as_str().unwrap_or_default());
        let another = self.kept.server.as_ref().is_some_and(|w| *w != id) && !id.is_empty();
        if id.is_empty() || another {
            // Its address belongs to something else today.
            self.kept.at = None;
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
        if let (Some(token), false) = (self.kept.tokens.get(&id), self.without_token) {
            me["token"] = json!(token);
            talk.token_sent = true;
        }
        self.without_token = false;
        talk.server = Some((id, name));
        talk.began = Instant::now();
        talk.ask(REGISTRY, "register", Some(me), Asked::Register);
        None
    }

    fn registered(&mut self, talk: &mut Talk, body: &Value) {
        if let (Some(token), Some((id, _))) = (body["token"].as_str(), &talk.server) {
            self.kept.tokens.insert(id.clone(), token.into());
            self.kept.server = Some(id.clone());
            self.kept.at = Some(talk.at);
            self.typed = None;
            self.save();
        }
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

    fn step(&mut self, step: &Step) {
        let place = &self.browsing;
        let kept = (0..place.level).rev().find(|l| !place.passed.contains(l));
        let back = place.level - kept.unwrap_or(0);
        let (ask, body) = (place.ask, browse::step(step, &place.output, back));
        self.ask(browse::SERVICE, "browse", Some(body), Asked::Step(ask));
    }

    fn load(&mut self, level: u64, from: usize, ask: u64) {
        let body = Some(browse::load(level, from));
        self.ask(browse::SERVICE, "load", body, Asked::Load { ask, from });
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
            Order::Browse { output, step, ask } => {
                if self.registered.is_some() {
                    let opens = matches!(step, Step::Open(_));
                    (self.browsing.ask, self.browsing.output) = (ask, output);
                    self.browsing.opens = opens;
                    self.browsing.through = None;
                    self.step(&step);
                }
                return None;
            }
            Order::More { level, from, ask } => {
                self.browsing.ask = ask;
                let body = browse::load(level, from);
                (browse::SERVICE, "load", body, Asked::Load { ask, from })
            }
            Order::Cover(key) => (IMAGE, "get_image", image(&key, COVER), Asked::Cover(key)),
            Order::Thumb { key, ask } => {
                (IMAGE, "get_image", image(&key, THUMB), Asked::Thumb(ask))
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
        let found: BTreeSet<SocketAddr> = found.ok()?.collect();
        // An IPv4 address comes first in this order, and is where a Roon Server listens.
        found.into_iter().next()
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
        let (orders, inputs) = channel();
        let (say, said) = channel();
        let way = Test {
            said: say,
            servers: servers.into(),
        };
        let link = Link::new(way, patience, kept, orders.clone(), inputs);
        let thread = std::thread::spawn(move || link.work());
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
        assert_eq!(me["extension_id"], EXTENSION);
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
            run.order(Order::Cover("k".into()));
            let request = guest.asked("com.roonlabs.image:1/get_image");
            assert_eq!(request.json()["scale"], "fit");
            match &picture {
                Some(bytes) => guest.picture(&request, bytes),
                None => guest.complete(&request, name, None),
            }
            run.news(News::Cover {
                key: "k".into(),
                picture,
            });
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
            ("Success", News::Moved { ask: 7 }),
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
        let (key, ask) = ("k".into(), 7);
        run.order(Order::Thumb { key, ask });
        let request = guest.asked("com.roonlabs.image:1/get_image");
        assert_eq!(request.json()["width"], THUMB);
        guest.picture(&request, b"jpeg");
        let picture = Some(b"jpeg".to_vec());
        run.news(News::Thumb { ask, picture });
        // Tried once more at the end.
        run.order(Order::Stop);
        assert_eq!(run.saved().saved, failed + 1);
        run.thread.join().unwrap();
        while guest.next().is_some() {}
    }

    #[test]
    fn a_step_of_a_search_ends_with_a_list_or_without() {
        let core = Core::new();
        let run = run(&[], known(&core), HASTY);
        let (mut guest, _) = core.listener(json!([]));
        run.zones();
        let go = |ask, step| {
            let output = "o1".into();
            run.order(Order::Browse { output, step, ask });
        };
        let list =
            |level| json!({"action": "list", "list": {"title": "L", "level": level, "count": 2}});
        let items = |title: &str| {
            let item = json!({"title": title, "item_key": "k"});
            json!({"list": {"title": "L", "level": 1, "count": 2}, "items": [item]})
        };
        go(1, Step::Search("a".into()));
        let first = guest.asked("com.roonlabs.browse:1/browse");
        assert_eq!(first.json()["input"], "a");
        assert_eq!(first.json()["pop_all"], true);
        assert_eq!(first.json()["zone_or_output_id"], "o1");
        // Another search before the answer: nothing more is asked or told of this one.
        go(2, Step::Search("b".into()));
        let second = guest.asked("com.roonlabs.browse:1/browse");
        guest.complete(&first, "Success", Some(list(1)));
        guest.complete(&second, "Success", Some(list(1)));
        let load = guest.asked("com.roonlabs.browse:1/load");
        assert_eq!(
            (&load.json()["level"], &load.json()["offset"]),
            (&json!(1), &json!(0))
        );
        guest.complete(&load, "Success", Some(items("b")));
        let page = |title: &str, from| browse::page(&items(title), from).unwrap();
        let news = |ask, heard| run.news(News::Browse { ask, heard });
        news(2, Heard::Page(page("b", 0)));
        let (level, from) = (1, 1);
        run.order(Order::More {
            level,
            from,
            ask: 3,
        });
        let load = guest.asked("com.roonlabs.browse:1/load");
        assert_eq!(load.json()["offset"], 1);
        guest.complete(&load, "Success", Some(items("c")));
        news(3, Heard::More(page("c", 1)));
        go(4, Step::Open("k".into()));
        let open = guest.asked("com.roonlabs.browse:1/browse");
        assert_eq!(open.json()["item_key"], "k");
        guest.complete(&open, "Success", Some(json!({"action": "none"})));
        news(4, Heard::Done);
        go(5, Step::Back);
        let back = guest.asked("com.roonlabs.browse:1/browse");
        assert_eq!(back.json()["pop_levels"], 1);
        guest.complete(&back, "InvalidLevels", None);
        news(5, Heard::Failed);
        go(6, Step::Back);
        let back = guest.asked("com.roonlabs.browse:1/browse");
        guest.complete(&back, "Success", Some(list(0)));
        let load = guest.asked("com.roonlabs.browse:1/load");
        guest.complete(&load, "InvalidLevel", None);
        news(6, Heard::Failed);
        run.stop(guest);
    }

    #[test]
    fn a_list_of_one_is_passed_through_both_ways() {
        let core = Core::new();
        let run = run(&[], known(&core), HASTY);
        let (mut guest, _) = core.listener(json!([]));
        run.zones();
        let told = |guest: &mut Guest, level: u64, titles: &[&str]| {
            let step = guest.asked("com.roonlabs.browse:1/browse");
            let list = json!({"title": "L", "level": level, "count": titles.len()});
            let body = json!({"action": "list", "list": list});
            guest.complete(&step, "Success", Some(body));
            let load = guest.asked("com.roonlabs.browse:1/load");
            let item =
                |t: &&str| json!({"title": t, "item_key": format!("{level}:{t}"), "hint": "list"});
            let items: Vec<Value> = titles.iter().map(item).collect();
            let body = json!({"list": list, "items": items});
            guest.complete(&load, "Success", Some(body.clone()));
            (
                step.json().clone(),
                Heard::Page(browse::page(&body, 0).unwrap()),
            )
        };
        let go = |ask, step| {
            let output = "o1".into();
            run.order(Order::Browse { output, step, ask });
        };
        let news = |ask, heard| run.news(News::Browse { ask, heard });
        // One result of a search is shown.
        go(1, Step::Search("a".into()));
        let (_, page) = told(&mut guest, 0, &["A"]);
        news(1, page);
        go(2, Step::Open("0:A".into()));
        told(&mut guest, 1, &["B"]);
        let (opened, _) = told(&mut guest, 2, &["C"]);
        assert_eq!(opened["item_key"], "1:B");
        let (opened, page) = told(&mut guest, 3, &["D", "E"]);
        assert_eq!(opened["item_key"], "2:C");
        news(2, page);
        go(3, Step::Open("3:D".into()));
        let (_, page) = told(&mut guest, 4, &["F", "G"]);
        news(3, page);
        for (ask, back, level, titles) in [(4, 1, 3, ["D", "E"].as_slice()), (5, 3, 0, &["A"])] {
            go(ask, Step::Back);
            let (asked, page) = told(&mut guest, level, titles);
            assert_eq!(asked["pop_levels"], back);
            news(ask, page);
        }
        // The one thing there is does not open: the list with it is where the server is, and is shown.
        go(6, Step::Open("0:A".into()));
        told(&mut guest, 1, &["B"]);
        let (_, page) = told(&mut guest, 2, &["C"]);
        let open = guest.asked("com.roonlabs.browse:1/browse");
        let no = json!({"action": "message", "message": "no", "is_error": true});
        guest.complete(&open, "Success", Some(no));
        news(6, page);
        let (text, error) = ("no".into(), true);
        news(6, Heard::Said { text, error });
        go(7, Step::Back);
        let (asked, _) = told(&mut guest, 0, &["A"]);
        assert_eq!(asked["pop_levels"], 2);
        // A list that cannot be had: the way back is from there all the same.
        go(8, Step::Open("0:A".into()));
        told(&mut guest, 1, &["B"]);
        let open = guest.asked("com.roonlabs.browse:1/browse");
        let list = json!({"title": "L", "level": 2, "count": 1});
        let body = json!({"action": "list", "list": list});
        guest.complete(&open, "Success", Some(body));
        let load = guest.asked("com.roonlabs.browse:1/load");
        guest.complete(&load, "InvalidLevel", None);
        news(8, Heard::Failed);
        go(9, Step::Back);
        let (asked, _) = told(&mut guest, 0, &["A"]);
        assert_eq!(asked["pop_levels"], 2);
        run.stop(guest);
    }

    #[test]
    fn the_servers_own_requests_are_answered() {
        let core = Core::new();
        let run = run(&[], known(&core), HASTY);
        let (mut guest, _) = core.listener(json!([]));
        let paired = json!({"paired_core_id": ID});
        // The numbers are those of requests of ours, which stay as they are.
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
