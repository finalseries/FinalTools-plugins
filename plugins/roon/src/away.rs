//! The hotkeys' work. A press is for the panel when one is open. When none is, this connects to the server by itself, does
//! what was pressed, and leaves again when nothing more comes. Until the first press it does nothing at all.

use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::Remote;

use crate::kept::{Kept, Store};
use crate::keys::{Keys, Press};
use crate::link::{Input, Link, News, Order, Patience, Way};
use crate::panel::Panel;
use crate::sood::Server;
use crate::zones::Zones;
use crate::{find, lock, win};

const TOO_LATE: &str = "没有连上 Roon Server";

pub enum Say {
    /// And when it was pressed, which may be a while ago.
    Press(Press, Instant),
    /// What the connection with this number says.
    News(u64, News),
    /// The panel was told how things are with the server.
    Told,
    /// A panel is there, which connects once the last is dropped: two connections of one extension would be in each
    /// other's way.
    Opened(Arc<Mutex<Panel>>, Remote, Sender<()>),
    /// It goes. The other end is dropped once its connection has ended.
    Closed(Receiver<()>),
    /// The process ends.
    End,
}

/// The registered hotkeys.
pub struct Hotkeys {
    say: Sender<Say>,
    now: Keys,
    /// Those that another program has.
    taken: Vec<Press>,
    listener: Option<win::Listener>,
}

impl Hotkeys {
    pub fn new(say: Sender<Say>) -> Hotkeys {
        Hotkeys {
            say,
            now: Keys::default(),
            taken: Vec::new(),
            listener: None,
        }
    }

    /// From now on these, and which of them another program has. That is tried again each time.
    pub fn set(&mut self, keys: &Keys) -> Vec<Press> {
        if self.now != *keys || !self.taken.is_empty() {
            // The ones before are given back first: these may be the same in another order.
            self.listener = None;
            self.taken.clear();
            self.now = keys.clone();
            let combos = keys.combos();
            if !combos.is_empty() {
                let say = self.say.clone();
                let on = move |press| say.send(Say::Press(press, Instant::now())).unwrap_or(());
                let (listener, taken) = win::listen(combos, on);
                (self.listener, self.taken) = (Some(listener), taken);
            }
        }
        self.taken.clone()
    }
}

/// How long to wait for what. Shorter in tests.
#[derive(Clone, Copy)]
pub struct Times {
    /// A press that cannot be done by then is not done any more: nobody wants music out of nowhere.
    pub press: Duration,
    /// Until the server is left when no other press comes.
    pub idle: Duration,
}

impl Default for Times {
    fn default() -> Times {
        Times {
            press: Duration::from_secs(8),
            idle: Duration::from_secs(60),
        }
    }
}

struct Away {
    store: Store,
    times: Times,
    say: Sender<Say>,
    panel: Option<Arc<Mutex<Panel>>>,
    /// Of the panel before, as long as it may have one.
    before: Option<Receiver<()>>,
    /// Pressed when the panel was about to go or had no zones yet, and until when each may be done.
    held: Vec<(Press, Instant)>,
    /// None until the first panel. Until then nothing can be said.
    remote: Option<Remote>,
    link: Option<Linked>,
    links: u64,
}

struct Linked {
    number: u64,
    orders: Sender<Input>,
    /// Closed when its thread has ended.
    over: Receiver<()>,
    /// The output that was shown last.
    output: Option<String>,
    zones: Option<Zones>,
    /// What was pressed and is not done yet.
    waiting: Vec<Press>,
    /// When to give up what waits, or to leave when nothing does.
    until: Instant,
}

struct Out {
    number: u64,
    say: Sender<Say>,
    store: Store,
}

impl Way for Out {
    fn tell(&mut self, news: News) {
        let _ = self.say.send(Say::News(self.number, news));
    }

    fn save(&mut self, kept: &Kept) -> bool {
        self.store.write(kept)
    }

    fn keys(&mut self, _: &Keys) -> Vec<Press> {
        // They are what brought this about.
        Vec::new()
    }

    fn find(&mut self, wanted: Option<&str>) -> Vec<Server> {
        find(wanted)
    }
}

/// Starts the thread, which goes on as long as the process.
pub fn start(store: Store, times: Times) -> Sender<Say> {
    let (say, said) = channel();
    let away = Away {
        store,
        times,
        say: say.clone(),
        panel: None,
        before: None,
        held: Vec::new(),
        remote: None,
        link: None,
        links: 0,
    };
    std::thread::spawn(move || away.work(&said));
    say
}

impl Away {
    fn work(mut self, said: &Receiver<Say>) {
        loop {
            let until = match &self.link {
                Some(link) => Some(link.until),
                None => self.held.iter().map(|h| h.1).min(),
            };
            let next = match until {
                Some(until) => said.recv_timeout(until.saturating_duration_since(Instant::now())),
                None => said.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match next {
                Ok(Say::Press(press, at)) => self.press(press, at + self.times.press),
                Ok(Say::Told) => self.hand(),
                Ok(Say::News(from, news)) => {
                    if self.link.as_ref().is_some_and(|l| l.number == from) {
                        self.news(news);
                    }
                }
                Ok(Say::Opened(panel, remote, _done)) => {
                    if let Some(link) = &mut self.link {
                        let waiting = std::mem::take(&mut link.waiting);
                        self.held
                            .extend(waiting.into_iter().map(|p| (p, link.until)));
                    }
                    self.leave();
                    self.wait();
                    (self.panel, self.remote) = (Some(panel), Some(remote));
                    self.hand();
                }
                Ok(Say::Closed(over)) => {
                    (self.panel, self.before) = (None, Some(over));
                    for (press, by) in std::mem::take(&mut self.held) {
                        self.press(press, by);
                    }
                }
                Ok(Say::End) => return self.leave(),
                Err(RecvTimeoutError::Timeout) if self.link.is_none() => self.hand(),
                Err(RecvTimeoutError::Timeout) => self.give_up(TOO_LATE),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn press(&mut self, press: Press, by: Instant) {
        if self.panel.is_some() {
            // Pressed again because nothing happened yet: that does not mean the opposite.
            if press != Press::Play || !self.held.iter().any(|h| h.0 == press) {
                self.held.push((press, by));
            }
            return self.hand();
        }
        self.wait();
        if Instant::now() > by {
            return self.say(TOO_LATE);
        }
        if self.link.is_none() {
            let Some(kept) = self.store.read() else {
                return self.say("请先打开 Roon 控制的面板，连接一次");
            };
            self.link = Some(self.connect(kept));
        }
        let Some(link) = &mut self.link else { return };
        if link.waiting.is_empty() {
            link.until = by;
        }
        // As above.
        if press != Press::Play || !link.waiting.contains(&press) {
            link.waiting.push(press);
        }
        self.work_off();
    }

    /// Gives the panel what is held, unless it can do nothing with it yet. What is too late is dropped.
    fn hand(&mut self) {
        let Some(panel) = &self.panel else { return };
        let (now, held) = (Instant::now(), self.held.len());
        self.held.retain(|h| h.1 > now);
        let late = self.held.len() < held;
        let panel = lock(panel);
        self.held.retain(|h| !panel.hotkey(h.0));
        drop(panel);
        if late {
            self.say(TOO_LATE);
        }
    }

    fn connect(&mut self, kept: Kept) -> Linked {
        self.links += 1;
        let number = self.links;
        let output = kept.shown.clone().or_else(|| kept.output.clone());
        let (orders, inputs) = channel();
        let (alive, over) = channel::<()>();
        let out = Out {
            number,
            say: self.say.clone(),
            store: self.store.clone(),
        };
        let link = Link::new(out, Patience::default(), kept, orders.clone(), inputs);
        std::thread::spawn(move || {
            let _alive = alive;
            link.work();
        });
        Linked {
            number,
            orders,
            over,
            output,
            zones: None,
            waiting: Vec::new(),
            until: Instant::now(),
        }
    }

    fn news(&mut self, news: News) {
        let Some(link) = &mut self.link else { return };
        match news {
            News::Zones(zones) => {
                link.zones = Some(zones);
                self.work_off();
            }
            News::Lost => link.zones = None,
            News::Failed => self.say("Roon 没有执行这个操作"),
            News::Found { .. } => self.give_up(TOO_LATE),
            News::Waiting { .. } => {
                self.give_up("要先在 Roon 的「设置 → 扩展」里启用 FinalTools");
            }
            News::Refused(_) => self.give_up("Roon Server 不接受这个扩展"),
            _ => {}
        }
    }

    /// Does what waits, if the zones are known.
    fn work_off(&mut self) {
        let Some(link) = &mut self.link else { return };
        let Some(zones) = &link.zones else { return };
        if link.waiting.is_empty() {
            return;
        }
        // What came late is read before the time that ran out is noticed.
        if Instant::now() > link.until {
            return self.give_up(TOO_LATE);
        }
        let zone = match &link.output {
            Some(output) => zones.with(output),
            None => zones.only(),
        };
        let mut wrong = None;
        for press in std::mem::take(&mut link.waiting) {
            match zone.map(|z| (z.id.clone(), z.pressed(press))) {
                Some((zone, Ok(what))) => {
                    let order = Order::Control { zone, what };
                    let _ = link.orders.send(Input::Order(order));
                }
                Some((_, Err(why))) => wrong = Some(why),
                None => wrong = Some("请先打开 Roon 控制的面板，选择播放区域"),
            }
        }
        link.until = Instant::now() + self.times.idle;
        if let Some(why) = wrong {
            self.say(why);
        }
    }

    /// Leaves, and says why when something was pressed for nothing.
    fn give_up(&mut self, why: &str) {
        if self.link.as_ref().is_some_and(|l| !l.waiting.is_empty()) {
            self.say(why);
        }
        self.leave();
    }

    fn leave(&mut self) {
        if let Some(link) = self.link.take() {
            let _ = link.orders.send(Input::Order(Order::Stop));
            // Seconds at most, when it is just connecting.
            let _ = link.over.recv();
        }
    }

    /// Until the connection of the panel before has ended.
    fn wait(&mut self) {
        if let Some(over) = self.before.take() {
            let _ = over.recv();
        }
    }

    fn say(&self, text: &str) {
        match &self.remote {
            Some(remote) => remote.notify(text, Level::Warning),
            None => win::beep(),
        }
    }
}
