//! Roon 控制, a FinalTools plug-in: what a Roon Server on the local network is playing, its transport, zones and
//! volumes, without Roon's own program open.
//!
//! One thread speaks with the server as long as the panel is open ([`link::Link`]) and tells the [`panel::Panel`] what it
//! heard; the panel draws itself and hands back what the person wants. Without a panel there are only the hotkeys the
//! person set ([`away`]). It speaks with nothing but Roon Servers: the ones
//! that answer on the local network ([`sood`]) or the one at the address the person typed.

#![cfg(windows)]
#![deny(unsafe_code)]

// The server of the tests is shared with `tests/host.rs`, which knows this crate by its name.
#[cfg(test)]
extern crate self as roon;
#[cfg(test)]
#[path = "../tests/core/mod.rs"]
mod core;

pub mod away;
pub mod browse;
pub mod kept;
pub mod keys;
pub mod link;
pub mod moo;
pub mod panel;
pub mod queue;
pub mod socket;
pub mod sood;
mod thumbs;
#[allow(unsafe_code)]
mod win;
pub mod zones;

use std::hash::{BuildHasher, Hasher, RandomState};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ft_plugin_guest::core::protocol::{RecordOutcome, RequestId, ToPlugin};
use ft_plugin_guest::{Host, Plugin, Remote};

use away::{Hotkeys, Say, Times};
use kept::{Kept, Store};
use keys::{Keys, Press};
use link::{Input, Link, News, Order, Patience, Way};
use panel::Panel;
use sood::Server;

/// How long `Open` waits for the server used last, so that the first tree is mostly the real one.
const FIRST: Duration = Duration::from_millis(150);
/// How long the end waits for what the person pressed last; FinalTools gives two seconds.
const LAST: Duration = Duration::from_millis(500);
/// How long servers have to answer: the one used last, and any.
const FOR_ONE: Duration = Duration::from_millis(1500);
const FOR_ALL: Duration = Duration::from_millis(800);

/// Another number each time. Good for telling questions apart and for a WebSocket's masks, not for a secret.
pub(crate) fn random() -> u128 {
    let half = || u128::from(RandomState::new().build_hasher().finish());
    half() << 64 | half()
}

/// Looks for servers, until the one that is `wanted` answers.
fn find(wanted: Option<&str>) -> Vec<Server> {
    let mut found: Vec<Server> = Vec::new();
    let wait = if wanted.is_some() { FOR_ONE } else { FOR_ALL };
    sood::look(wait, |server| {
        let enough = wanted == Some(&server.id);
        if !found.iter().any(|f| f.id == server.id) {
            found.push(server);
        }
        enough
    });
    found
}

/// The record, or what a hotkey saved after it: without a panel the record cannot be.
fn newest(store: &Store, record: Kept) -> Kept {
    let away = store.read().filter(|away| away.saved > record.saved);
    away.unwrap_or(record)
}

pub struct Roon {
    open: Option<Open>,
    store: Store,
    hotkeys: Arc<Mutex<Hotkeys>>,
    /// To the hotkeys' thread.
    away: Sender<Say>,
}

impl Default for Roon {
    /// Made once, when the process starts, which is with FinalTools: the hotkeys work from here on, and nothing else tells
    /// that it is time for it. FinalTools has it work in the plug-in's own folder.
    fn default() -> Roon {
        let folder = std::env::current_dir().unwrap_or_default();
        Roon::new(folder, Times::default())
    }
}

impl Drop for Roon {
    fn drop(&mut self) {
        self.close();
        let _ = self.away.send(Say::End);
    }
}

struct Open {
    panel: Arc<Mutex<Panel>>,
    orders: Sender<Input>,
    /// Closed when the thread has ended; and once more, for the hotkeys.
    over: Receiver<()>,
    gone: Receiver<()>,
}

impl Open {
    fn panel(&self) -> MutexGuard<'_, Panel> {
        lock(&self.panel)
    }
}

fn lock(panel: &Mutex<Panel>) -> MutexGuard<'_, Panel> {
    panel.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The thread's way out.
struct Out {
    panel: Arc<Mutex<Panel>>,
    remote: Remote,
    /// Whether the host keeps records.
    keeps: bool,
    saved: u32,
    store: Store,
    hotkeys: Arc<Mutex<Hotkeys>>,
    away: Sender<Say>,
    /// Told when there is more to show than that it looks.
    first: Sender<()>,
}

impl Way for Out {
    fn tell(&mut self, news: News) {
        let first = !matches!(news, News::Looking | News::Keys { .. });
        // The hotkeys may have waited for one of these.
        let known = matches!(
            news,
            News::Zones(_) | News::Found { .. } | News::Waiting { .. } | News::Refused(_)
        );
        lock(&self.panel).news(news);
        if known {
            let _ = self.away.send(Say::Told);
        }
        if first {
            let _ = self.first.send(());
        }
    }

    fn save(&mut self, kept: &Kept) -> bool {
        if self.keeps {
            self.saved += 1;
            self.remote.save(RequestId(self.saved), &kept.write());
        }
        self.store.write(kept)
    }

    fn keys(&mut self, keys: &Keys) -> Vec<Press> {
        let hotkeys = self.hotkeys.lock();
        hotkeys.unwrap_or_else(PoisonError::into_inner).set(keys)
    }

    fn find(&mut self, wanted: Option<&str>) -> Vec<Server> {
        find(wanted)
    }
}

impl Roon {
    /// Works in this folder.
    pub fn new(folder: PathBuf, times: Times) -> Roon {
        let store = Store::new(folder);
        let away = away::start(store.clone(), times);
        let mut hotkeys = Hotkeys::new(away.clone());
        if let Some(kept) = store.read() {
            hotkeys.set(&kept.keys);
        }
        Roon {
            open: None,
            store,
            hotkeys: Arc::new(Mutex::new(hotkeys)),
            away,
        }
    }

    fn open(&mut self, record: Option<RecordOutcome>, payload: &[u8], host: &Host) {
        self.close();
        let kept = match record {
            Some(RecordOutcome::Data { .. }) => Kept::read(payload),
            _ => Kept::default(),
        };
        let (first, shown) = channel();
        let ((alive, over), (alive_too, gone)) = (channel::<()>(), channel::<()>());
        let alive = (alive, alive_too);
        let (orders, inputs) = channel();
        let panel = Panel::new(host.remote(), orders.clone());
        let panel = Arc::new(Mutex::new(panel));
        let out = Out {
            panel: panel.clone(),
            remote: host.remote(),
            keeps: record.is_some(),
            saved: 0,
            store: self.store.clone(),
            hotkeys: self.hotkeys.clone(),
            away: self.away.clone(),
            first,
        };
        let (free, freed) = channel();
        let opened = Say::Opened(panel.clone(), host.remote(), free);
        let _ = self.away.send(opened);
        let (store, back) = (self.store.clone(), orders.clone());
        std::thread::spawn(move || {
            let _alive = alive;
            // The connection before this one may have saved something on its way out.
            let _ = freed.recv();
            let kept = newest(&store, kept);
            lock(&out.panel).choose(kept.output.clone());
            Link::new(out, Patience::default(), kept, back, inputs).work();
        });
        let _ = shown.recv_timeout(FIRST);
        lock(&panel).draw();
        self.open = Some(Open {
            panel,
            orders,
            over,
            gone,
        });
    }

    fn close(&mut self) -> Option<Receiver<()>> {
        let open = self.open.take()?;
        open.panel().close();
        let _ = self.away.send(Say::Closed(open.gone));
        let _ = open.orders.send(Input::Order(Order::Stop));
        Some(open.over)
    }
}

impl Plugin for Roon {
    fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
        match (message, &self.open) {
            (ToPlugin::Open { record, .. }, _) => self.open(record, payload, host),
            (ToPlugin::Close, _) => {
                if let Some(over) = self.close() {
                    let _ = over.recv_timeout(LAST);
                }
            }
            (ToPlugin::Event { event }, Some(open)) => open.panel().event(event),
            (ToPlugin::Input { text }, Some(open)) => open.panel().input(&text),
            _ => {}
        }
    }

    fn quit(&mut self, _: &mut Host) {
        if let Some(over) = self.close() {
            let _ = over.recv_timeout(LAST);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{zone, Core, Guest, ID, TOKEN};
    use ft_plugin_guest::core::protocol::FromPlugin;
    use ft_plugin_guest::{deliver, sent};
    use serde_json::json;
    use std::time::Instant;

    /// An empty one that goes when it is dropped.
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new() -> Folder {
            let name = format!("roon-test-{:032x}", random());
            let folder = Folder(std::env::temp_dir().join(name));
            std::fs::create_dir(&folder.0).unwrap();
            folder
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn kept(core: &Core, keys: Keys) -> Kept {
        Kept {
            server: Some(ID.into()),
            at: Some(core.at()),
            tokens: [(ID.into(), TOKEN.into())].into(),
            shown: Some("o2".into()),
            output: None,
            keys,
            saved: 5,
        }
    }

    /// Written, and never registered: that is not what these tests are about.
    fn keys() -> Keys {
        let play = "none that reads".into();
        Keys {
            play,
            ..Keys::default()
        }
    }

    fn zones() -> serde_json::Value {
        json!([zone(1, "playing", "A", 30), zone(2, "paused", "B", 30)])
    }

    fn controlled(guest: &mut Guest) -> (String, String) {
        let request = guest.asked("com.roonlabs.transport:2/control");
        guest.complete(&request, "Success", None);
        let text = |key: &str| request.json()[key].as_str().unwrap().to_string();
        (text("zone_or_output_id"), text("control"))
    }

    /// Waits until the panel shows a zone.
    fn until_shown() {
        let by = Instant::now() + Duration::from_secs(10);
        let shows = |m: &(FromPlugin, _)| matches!(&m.0, FromPlugin::Ui { tree } if tree.find("transport").is_some());
        while !sent().iter().any(shows) {
            assert!(Instant::now() < by);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn say(roon: &Roon, press: Press) {
        roon.away.send(Say::Press(press, Instant::now())).unwrap();
    }

    #[test]
    fn a_hotkey_works_without_a_panel_and_leaves_again() {
        let (folder, core) = (Folder::new(), Core::new());
        Store::new(folder.0.clone()).write(&kept(&core, keys()));
        let times = Times {
            idle: Duration::from_millis(1500),
            ..Times::default()
        };
        let roon = Roon::new(folder.0.clone(), times);
        let press = |press| say(&roon, press);
        for _ in 0..2 {
            // The second one while it is on its way does not take the first one back.
            press(Press::Play);
            press(Press::Play);
            let (mut guest, _) = core.listener(zones());
            assert_eq!(controlled(&mut guest), ("z2".into(), "playpause".into()));
            press(Press::Previous);
            assert_eq!(controlled(&mut guest), ("z2".into(), "previous".into()));
            // It leaves, and comes back for the next press.
            assert_eq!(guest.next(), None);
        }
        // What the server gave anew is not lost, though there was no panel to save the record.
        let newer = Store::new(folder.0.clone()).read().unwrap();
        assert_eq!(newer.saved, 7);
    }

    #[test]
    fn with_a_panel_a_hotkey_is_the_panels() {
        let (folder, core) = (Folder::new(), Core::new());
        let kept = Kept {
            output: Some("o2".into()),
            ..kept(&core, keys())
        };
        let store = Store::new(folder.0.clone());
        store.write(&kept);
        let mut roon = Roon::new(folder.0.clone(), Times::default());
        say(&roon, Press::Play);
        let (mut away, _) = core.listener(zones());
        assert_eq!(controlled(&mut away).1, "playpause");
        // The panel connects once that one has left. Its record is the older one.
        let old = Kept {
            shown: Some("o1".into()),
            output: Some("o1".into()),
            saved: 1,
            ..kept.clone()
        };
        let record = old.write();
        let size = record.len() as u64;
        let (api, data) = (2, Some(RecordOutcome::Data { size }));
        let open = ToPlugin::Open { api, record: data };
        let server = std::thread::spawn(move || {
            assert_eq!(away.next(), None);
            let (mut guest, _) = core.listener(zones());
            guest.asked("com.roonlabs.image:1/get_image");
            let done = controlled(&mut guest);
            assert_eq!(guest.next(), None);
            (done, core)
        });
        deliver(&mut roon, open, &record);
        until_shown();
        say(&roon, Press::Play);
        std::thread::sleep(Duration::from_millis(200));
        deliver(&mut roon, ToPlugin::Close, &[]);
        let (done, core) = server.join().unwrap();
        assert_eq!(done, ("z2".into(), "playpause".into()));
        // And without one again.
        say(&roon, Press::Previous);
        let (mut away, _) = core.listener(zones());
        assert_eq!(controlled(&mut away).1, "previous");
    }

    #[test]
    fn a_press_that_waits_when_a_panel_opens_is_done_by_the_panel() {
        let (folder, core) = (Folder::new(), Core::new());
        let kept = Kept {
            output: Some("o2".into()),
            ..kept(&core, keys())
        };
        Store::new(folder.0.clone()).write(&kept);
        let mut roon = Roon::new(folder.0.clone(), Times::default());
        say(&roon, Press::Previous);
        // The server says nothing more for now.
        let (mut away, _) = core.guest();
        let server = std::thread::spawn(move || {
            assert_eq!(away.next(), None);
            let (mut guest, register) = core.guest();
            // More is pressed before the panel has any zones.
            std::thread::sleep(Duration::from_millis(300));
            guest.registered(&register);
            let asked = guest.asked("com.roonlabs.transport:2/subscribe_zones");
            guest.go_on(&asked, "Subscribed", json!({"zones": zones()}));
            guest.asked("com.roonlabs.image:1/get_image");
            let done = [controlled(&mut guest), controlled(&mut guest)];
            assert_eq!(guest.next(), None);
            done
        });
        let again = roon.away.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            for press in [Press::Play, Press::Play] {
                again.send(Say::Press(press, Instant::now())).unwrap();
            }
        });
        let (api, record) = (2, None);
        deliver(&mut roon, ToPlugin::Open { api, record }, &[]);
        until_shown();
        std::thread::sleep(Duration::from_millis(300));
        deliver(&mut roon, ToPlugin::Close, &[]);
        let done = ["previous", "playpause"].map(|what| ("z2".into(), what.into()));
        assert_eq!(server.join().unwrap(), done);
    }

    #[test]
    fn a_panel_shows_what_was_chosen_in_the_one_just_before() {
        let (folder, core) = (Folder::new(), Core::new());
        let kept = Kept {
            output: Some("o1".into()),
            ..kept(&core, keys())
        };
        Store::new(folder.0.clone()).write(&kept);
        let mut roon = Roon::new(folder.0.clone(), Times::default());
        let server = std::thread::spawn(move || {
            let (mut guest, _) = core.listener(zones());
            while guest.next().is_some() {}
            let (mut guest, _) = core.listener(zones());
            guest.asked("com.roonlabs.image:1/get_image").json()["image_key"].clone()
        });
        let open = || ToPlugin::Open {
            api: 2,
            record: None,
        };
        deliver(&mut roon, open(), &[]);
        until_shown();
        let orders = &roon.open.as_ref().unwrap().orders;
        for output in ["o1", "o2"].into_iter().cycle().take(20) {
            let order = Order::Keep(output.into());
            orders.send(Input::Order(order)).unwrap();
        }
        deliver(&mut roon, open(), &[]);
        assert_eq!(server.join().unwrap(), "cover of B");
    }

    #[test]
    fn a_hotkey_while_the_panel_goes_waits_for_its_connection_to_end() {
        let (folder, core) = (Folder::new(), Core::new());
        Store::new(folder.0.clone()).write(&kept(&core, keys()));
        let roon = Roon::new(folder.0.clone(), Times::default());
        let (tx, _orders) = channel();
        let mut panel = Panel::new(Host::default().remote(), tx);
        panel.close();
        let panel = Arc::new(Mutex::new(panel));
        let (free, freed) = channel();
        let opened = Say::Opened(panel, Host::default().remote(), free);
        roon.away.send(opened).unwrap();
        assert!(freed.recv().is_err());
        // Its connection is still there after it was closed.
        say(&roon, Press::Previous);
        let (alive, gone) = channel();
        roon.away.send(Say::Closed(gone)).unwrap();
        let ended = Arc::new(Mutex::new(false));
        let end = ended.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            *end.lock().unwrap() = true;
            drop(alive);
        });
        let (mut guest, _) = core.listener(zones());
        assert!(*ended.lock().unwrap());
        assert_eq!(controlled(&mut guest), ("z2".into(), "previous".into()));
    }

    #[test]
    fn a_press_that_cannot_be_done_is_said_and_forgotten() {
        let (folder, core) = (Folder::new(), Core::new());
        Store::new(folder.0.clone()).write(&kept(&core, keys()));
        let times = Times {
            press: Duration::from_millis(400),
            ..Times::default()
        };
        let mut roon = Roon::new(folder.0.clone(), times);
        // One panel, so that there is a way to say something.
        let (api, record) = (2, None);
        let server = std::thread::spawn(move || {
            let (mut guest, _) = core.listener(zones());
            while guest.next().is_some() {}
            // It never answers the registration.
            let (mut guest, _) = core.guest();
            assert_eq!(guest.next(), None);
            let (mut guest, _) = core.listener(zones());
            guest.asked("com.roonlabs.transport:2/control").json()["control"].clone()
        });
        deliver(&mut roon, ToPlugin::Open { api, record }, &[]);
        until_shown();
        deliver(&mut roon, ToPlugin::Close, &[]);
        sent();
        let press = |press| say(&roon, press);
        press(Press::Previous);
        std::thread::sleep(Duration::from_millis(1200));
        let said = |m: (FromPlugin, _)| match m.0 {
            FromPlugin::Notify { text, .. } => Some(text),
            _ => None,
        };
        let said: Vec<String> = sent().into_iter().filter_map(said).collect();
        assert_eq!(said, ["没有连上 Roon Server"]);
        // Nor is one that is told late, though the server is there.
        let long_ago = Instant::now() - Duration::from_secs(1);
        roon.away
            .send(Say::Press(Press::Previous, long_ago))
            .unwrap();
        // The first press is not done late.
        press(Press::Play);
        assert_eq!(server.join().unwrap(), "playpause");
    }
}
