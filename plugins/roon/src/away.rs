//! The hotkeys' work. A press is for the window when it is open. When it is not, this connects to the server by itself, does
//! what was pressed, and leaves again when nothing more comes. Until the first press it does nothing at all.

use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::Remote;
use lang::{tr, Text};

use crate::kept::{Kept, Source, Store};
use crate::keys::{Keys, Press};
use crate::link::{Desk, Input, Link, News, Order, Patience, Way};
use crate::player::Player;
use crate::sood::Server;
use crate::zones::Zones;
use crate::{find, lock, win};

const TOO_LATE: Text = Text::new("没有连上 Roon Server", "Couldn’t connect to Roon Server");

pub enum Say {
    /// And when it was pressed, which may be a while ago.
    Press(Press, Instant),
    /// What the connection with this number says.
    News(u64, News),
    /// The player was told how things are with the server.
    Told,
    /// A player is there, which connects once the last is dropped: two connections of one extension would be in each
    /// other's way.
    Opened(Arc<Mutex<Player>>, Remote, Sender<()>),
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
    player: Option<Arc<Mutex<Player>>>,
    /// Of the player before, as long as it may have one.
    before: Option<Receiver<()>>,
    /// What was pressed and is not done yet, and until when each may be: with no zones yet, or a player about to go.
    held: Vec<(Press, Instant)>,
    /// None until the first player. Until then nothing can be said.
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
    /// When to leave, with nothing held.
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
    let away = Away::new(store, times, say.clone());
    std::thread::spawn(move || away.work(&said));
    say
}

impl Away {
    fn new(store: Store, times: Times, say: Sender<Say>) -> Away {
        Away {
            store,
            times,
            say,
            player: None,
            before: None,
            held: Vec::new(),
            remote: None,
            link: None,
            links: 0,
        }
    }

    fn work(mut self, said: &Receiver<Say>) {
        loop {
            let held = self.held.iter().map(|h| h.1).min();
            let until = held.or_else(|| self.link.as_ref().map(|l| l.until));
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
                Ok(Say::Opened(player, remote, _done)) => {
                    self.leave();
                    self.wait();
                    (self.player, self.remote) = (Some(player), Some(remote));
                    self.hand();
                }
                Ok(Say::Closed(over)) => {
                    (self.player, self.before) = (None, Some(over));
                    for (press, by) in std::mem::take(&mut self.held) {
                        self.press(press, by);
                    }
                }
                Ok(Say::End) => return self.leave(),
                Err(RecvTimeoutError::Timeout) => {
                    self.drop_late();
                    if self.held.is_empty() {
                        self.leave();
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn press(&mut self, press: Press, by: Instant) {
        if self.player.is_some() {
            self.hold(press, by);
            return self.hand();
        }
        self.wait();
        if Instant::now() > by {
            return self.say(TOO_LATE.s());
        }
        if self.link.is_none() {
            let Some(kept) = self.store.read() else {
                return self.say(tr!(
                    "请先打开「音乐」，连接一次",
                    "Open Music and connect once first"
                ));
            };
            if kept.source == Source::YouTube {
                // What is to be played is only known while it plays.
                return self.say(tr!(
                    "请先打开播放器，选一首歌",
                    "Open the player and choose a song first"
                ));
            }
            self.link = Some(self.connect(kept));
        }
        self.hold(press, by);
        self.work_off();
    }

    fn hold(&mut self, press: Press, by: Instant) {
        self.drop_late();
        // Pressed again because nothing happened yet: that does not mean the opposite, but it is wanted for longer.
        let mut again = self.held.iter_mut();
        match again.find(|h| press == Press::Play && h.0 == press) {
            Some(held) => held.1 = held.1.max(by),
            None => self.held.push((press, by)),
        }
    }

    fn drop_late(&mut self) {
        let (now, held) = (Instant::now(), self.held.len());
        self.held.retain(|h| h.1 > now);
        if self.held.len() < held {
            self.say(TOO_LATE.s());
        }
    }

    /// Gives the player what is held, unless it can do nothing with it yet. What is too late is dropped.
    fn hand(&mut self) {
        let Some(player) = self.player.clone() else {
            return;
        };
        // The player may be busy for a while: what is late is seen after that.
        let mut player = lock(&player);
        self.drop_late();
        self.held.retain(|h| !player.hotkey(h.0, h.1));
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
        let desk = Desk::new(out, kept);
        let link = Link::new(desk, Patience::default(), orders.clone(), inputs);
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
            News::Failed => self.say(tr!("Roon 没有执行这个操作", "Roon didn’t do that")),
            News::Unkept => self.say(tr!("本机未能保存 Roon 设置，重新启动后可能需要重新授权", "Couldn’t save the Roon settings on this PC. Roon may ask you to enable the extension again after a restart")),
            News::Found { .. } => self.give_up(TOO_LATE.s()),
            News::Waiting { .. } => {
                self.give_up(tr!("要先在 Roon 的「设置 → 扩展」里启用 FinalTools", "Enable FinalTools in Roon first, under Settings → Extensions"));
            }
            News::Refused(_) => self.give_up(tr!("Roon Server 不接受这个扩展", "Roon Server doesn’t accept this extension")),
            _ => {}
        }
    }

    /// Does what is held, if the zones are known.
    fn work_off(&mut self) {
        // What came late is read before the time that ran out is noticed.
        self.drop_late();
        let Some(link) = &mut self.link else { return };
        let Some(zones) = &link.zones else { return };
        if self.held.is_empty() {
            return;
        }
        let zone = match &link.output {
            Some(output) => zones.with(output),
            None => zones.only(),
        };
        let mut wrong = None;
        for (press, by) in std::mem::take(&mut self.held) {
            match zone.map(|z| (z.id.clone(), z.pressed(press))) {
                Some((zone, Ok(what))) => {
                    let order = Order::Press { zone, what, by };
                    let _ = link.orders.send(Input::Order(order));
                }
                Some((_, Err(why))) => wrong = Some(why),
                None => {
                    wrong = Some(Text::new(
                        "请先打开「音乐」，选择播放区域",
                        "Open Music and choose a zone first",
                    ))
                }
            }
        }
        link.until = Instant::now() + self.times.idle;
        if let Some(why) = wrong {
            self.say(&why);
        }
    }

    /// Leaves, and says why when something was pressed for nothing.
    fn give_up(&mut self, why: &str) {
        if !std::mem::take(&mut self.held).is_empty() {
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

    /// Until the connection of the player before has ended.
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::zone;
    use serde_json::json;

    fn zones() -> Zones {
        let mut zones = Zones::default();
        let told = json!({"zones": [zone(1, "playing", "A", 30)]});
        zones.hear("Subscribed", &told);
        zones
    }

    /// Nothing is saved, so that it connects to nothing; and what its player orders.
    fn away() -> (Away, Arc<Mutex<Player>>, Receiver<Input>) {
        let nowhere = Store::new(std::env::temp_dir().join("roon-test-none"));
        let mut away = Away::new(nowhere, Times::default(), channel().0);
        let (tx, orders) = channel();
        let player = Player::new(tx, Arc::new(|| ()));
        let player = Arc::new(Mutex::new(player));
        away.player = Some(player.clone());
        (away, player, orders)
    }

    fn controls(orders: &Receiver<Input>) -> Vec<&'static str> {
        let what = |input| match input {
            Input::Order(Order::Press { what, .. }) => Some(what),
            _ => None,
        };
        orders.try_iter().filter_map(what).collect()
    }

    const LONG: Duration = Duration::from_secs(600);

    #[test]
    fn each_press_has_its_own_time() {
        let (mut away, player, orders) = away();
        let now = Instant::now();
        let held = vec![(Press::Previous, now), (Press::Play, now + LONG)];
        away.held = held.clone();
        lock(&player).news(News::Zones(zones()));
        away.hand();
        assert_eq!(controls(&orders), ["playpause"]);
        assert_eq!(away.held, []);
        // The same without a player.
        away.player = None;
        away.held = held;
        let (tx, orders) = channel();
        away.link = Some(Linked {
            number: 1,
            orders: tx,
            over: channel().1,
            output: None,
            zones: Some(zones()),
            until: now,
        });
        away.work_off();
        assert_eq!(controls(&orders), ["playpause"]);
        assert_eq!(away.held, []);
    }

    #[test]
    fn pressed_twice_is_once_unless_the_first_is_too_late() {
        let (mut away, player, orders) = away();
        let now = Instant::now();
        away.held = vec![(Press::Play, now)];
        away.press(Press::Play, now + LONG);
        // The later one counts.
        away.press(Press::Play, now + 2 * LONG);
        away.press(Press::Play, now + LONG);
        assert_eq!(away.held, [(Press::Play, now + 2 * LONG)]);
        lock(&player).news(News::Zones(zones()));
        away.hand();
        assert_eq!(controls(&orders), ["playpause"]);
    }

    #[test]
    fn what_gets_late_while_the_panel_is_busy_is_not_done() {
        let (mut away, player, orders) = away();
        lock(&player).news(News::Zones(zones()));
        let by = Instant::now() + Duration::from_millis(100);
        away.held = vec![(Press::Play, by)];
        let (busy, is_busy) = channel();
        let other = std::thread::spawn(move || {
            let _held = lock(&player);
            busy.send(()).unwrap();
            while Instant::now() <= by {
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        is_busy.recv().unwrap();
        away.hand();
        other.join().unwrap();
        assert_eq!(controls(&orders), [""; 0]);
        assert_eq!(away.held, []);
    }
}
