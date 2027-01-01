//! What the plug-in knows and does, whether or not there is a window: the devices that are there, what goes to them and
//! comes from them, and the settings. Every thread works on the one [`State`]; none keeps it while it waits for a network.

use std::collections::{BTreeMap, HashSet};
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::Remote;
use lang::{tr, trf, Text};

use crate::both::Both;
use crate::client::{Address, Client, Failure, Load};
use crate::desk::{self, Desk, Note};
use crate::desktop::Desktop;
use crate::find::{scan, Finder};
use crate::http::{encode, Stop};
use crate::page;
use crate::proto::{self, clean, mime, written, Accepted, FileInfo, Info, Offer, Times};
use crate::scene::{Look, Scene};
use crate::server::{Server, Slot};
use crate::settings::{Settings, Store};
use crate::tls::{secret, Identity};

/// Devices that are remembered, and transfers.
const MAX_DEVICES: usize = 100;
const MAX_TRANSFERS: usize = 30;
/// Devices that are asked at once who they are.
const MAX_PROBES: usize = 32;
/// For the answer of a device that asks nobody.
const SOON: Duration = Duration::from_secs(4);
/// For one that has to write a file first.
const STORED: Duration = Duration::from_secs(120);
/// How often all is drawn at most, and how often a transfer says how far it is.
const FRAME: Duration = Duration::from_millis(40);
const STEP: Duration = Duration::from_millis(120);
/// How long the devices have to answer before every address is asked.
const ANSWERS: Duration = Duration::from_millis(2500);
/// Why nothing went when the other person did not want it.
pub const DECLINED: Text = Text::new("对方没有接收", "The other device declined");
pub const CANCELLED: Text = Text::new("对方取消了", "The other device canceled the transfer");
/// It was asked for where nobody could give it.
pub const PIN: Text = Text::new(
    "对方要 PIN，请重新发送一次",
    "The other device needs a PIN. Send again to enter it",
);
pub const UNSAVED: Text = Text::new(
    "设置未能保存，重新启动后可能恢复原状。",
    "Couldn’t save your settings. They may go back to what they were after a restart.",
);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// This plug-in's own number for it.
    pub id: u64,
    pub alias: String,
    pub model: String,
    pub look: Look,
    pub at: Address,
    /// What it has shown with TLS. Without, only what it says.
    pub fingerprint: String,
}

impl Device {
    /// Whether this is the same one, though it may have another name or address by now. One without TLS can say that it is
    /// anybody, so it is never one with.
    pub fn same(&self, other: &Device) -> bool {
        self.fingerprint == other.fingerprint && self.at.secure == other.at.secure
    }
}

/// A file that is to be sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub path: PathBuf,
    /// With the folders it is in, when a folder was chosen.
    pub name: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cargo {
    Files(Arc<Vec<Item>>),
    Text(Arc<str>),
}

impl Cargo {
    /// Only the exact ids sent by `offered` may be requested, even when other strings parse to the same index.
    fn offered_size(&self, id: &str) -> Option<u64> {
        let index = id.parse::<usize>().ok()?;
        if id != index.to_string() {
            return None;
        }
        match self {
            Cargo::Files(items) => Some(items.get(index)?.size),
            Cargo::Text(text) => (index == 0).then_some(text.len() as u64),
        }
    }

    fn what(&self) -> Both {
        match self {
            Cargo::Files(items) => what(items.len(), items.iter().map(|i| i.name.as_str())),
            Cargo::Text(_) => Text::new("文字", "text").into(),
        }
    }
}

/// `照片.jpg`, or how many there are.
pub fn what<'a>(count: usize, mut names: impl Iterator<Item = &'a str>) -> Both {
    match (count, names.next()) {
        (1, Some(name)) => clean(name, 60).as_str().into(),
        (count, _) => Both::of(|| files(count)),
    }
}

pub fn files(count: usize) -> String {
    trf!(zh: ("{count} 个文件"), en: ("{}", lang::count(count, "file", "files")))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Somebody is asked whether they want it.
    Waiting,
    Moving,
    /// The other device wants a PIN; whether one was given that is not it.
    Pin(bool),
    Done,
    /// By the person here.
    Cancelled,
    Failed(Both),
}

impl Stage {
    pub fn over(&self) -> bool {
        matches!(self, Stage::Done | Stage::Cancelled | Stage::Failed(_))
    }
}

/// Something on its way, or that was.
#[derive(Debug)]
pub struct Transfer {
    pub id: u64,
    pub out: bool,
    pub who: String,
    pub what: Both,
    pub total: u64,
    pub moved: Arc<AtomicU64>,
    pub stage: Stage,
    /// Which file it is at, of how many.
    pub at_file: (usize, usize),
    /// How many did not get there, when it is over and some did.
    pub lost: usize,
    /// What it was sent as: see [`Desk::batch`].
    pub batch: u64,
    /// The first thing that was received.
    pub at: Option<PathBuf>,
    pub stop: Arc<Stop>,
    /// What it was, or what of it is still to be sent, to try again.
    pub job: Option<(Device, Cargo)>,
    /// The other device's name for it, once it has one.
    session: Option<(IpAddr, String)>,
}

impl Transfer {
    pub fn new(out: bool, who: &str, what: Both, total: u64) -> Transfer {
        Transfer {
            id: 0,
            out,
            who: who.into(),
            what,
            total,
            moved: Arc::default(),
            stage: Stage::Waiting,
            at_file: (0, 0),
            lost: 0,
            batch: 0,
            at: None,
            stop: Arc::default(),
            job: None,
            session: None,
        }
    }
}

#[derive(Default)]
pub struct State {
    pub settings: Settings,
    /// The settings are kept: the person chose or set something once.
    pub used: bool,
    /// They have a page in FinalTools, and the way there while the person looks at it.
    pub apart: bool,
    pub sheet: Option<Remote>,
    /// The person is asked there for the folder.
    pub placing: bool,
    pub devices: Vec<Device>,
    /// Those that were heard of since they were looked for last.
    pub heard: HashSet<u64>,
    /// The newest first.
    pub transfers: Vec<Transfer>,
    /// The window, while it is open.
    pub desk: Option<Desk>,
    /// The panel that was closed just now, in case the person comes back to it.
    pub left: Option<Desk>,
    /// The window is FinalTools' panel, and it is to be seen.
    pub hosted: bool,
    pub seen: bool,
    /// The cards at the corner of the screen.
    pub notes: Vec<Note>,
    pub slot: Slot,
    /// FinalTools' theme, once it said.
    pub dark: Option<bool>,
    /// No port could be had.
    pub deaf: bool,
    pub(crate) unsaved: bool,
    pub(crate) temporary_identity: bool,
    /// Which search for devices is on.
    search: Option<u64>,
    /// The way to FinalTools, from when it opened the plug-in until all of that is over.
    host: Option<Remote>,
    dirty: bool,
    over: bool,
    given: u64,
}

impl State {
    pub fn number(&mut self) -> u64 {
        self.given += 1;
        self.given
    }

    pub fn add(&mut self, mut transfer: Transfer) -> u64 {
        transfer.id = self.number();
        let id = transfer.id;
        self.transfers.insert(0, transfer);
        while self.transfers.len() > MAX_TRANSFERS {
            let old = self.transfers.iter().rposition(|t| t.stage.over());
            let Some(old) = old else { break };
            self.transfers.remove(old);
        }
        id
    }

    pub fn transfer(&mut self, id: u64) -> Option<&mut Transfer> {
        self.transfers.iter_mut().find(|t| t.id == id)
    }

    /// Tells FinalTools once there is no window, no card and nothing on its way: it may be updated then, and where the
    /// plug-in is not to stay in the background, it ends this process. Of its own panel it knows that by itself.
    fn rest(&mut self, scene: &Scene) {
        if self.hosted {
            return;
        }
        // Without the window nobody can give a PIN any more.
        let done = |t: &Transfer| t.stage.over() || matches!(t.stage, Stage::Pin(_));
        if !scene.is_empty() || !self.transfers.iter().all(done) {
            return;
        }
        if let Some(host) = self.host.take() {
            host.close();
        }
    }

    /// To the person, by way of FinalTools, when there is no window to say it in.
    pub fn tell(&self, text: &str) {
        if let Some(host) = &self.host {
            host.notify(text, Level::Error);
        }
    }

    /// FinalTools' panel is not there after all.
    pub(crate) fn no_panel(&mut self) {
        self.tell(tr!(
            "互传没能打开，请再试一次",
            "LocalSend Transfer couldn’t open. Try again"
        ));
        if let Some(host) = &self.host {
            host.close();
        }
    }

    /// Whether the person sees at the device how it went with what was sent to it as `batch`: not when there is something else
    /// to be sent by now.
    fn seen_at(&self, device: &Device, batch: u64) -> bool {
        let there = self.devices.iter().any(|d| d.same(device)) && (self.seen || !self.hosted);
        there && self.desk.as_ref().is_some_and(|d| d.batch == batch)
    }

    pub fn looking(&self) -> bool {
        self.search.is_some()
    }
}

/// Where the plug-in listens.
#[derive(Clone, Copy, Debug)]
pub struct Listen {
    pub ip: Ipv4Addr,
    pub port: u16,
    /// Whether it looks for devices in the network, and is there for them to find.
    pub find: bool,
}

impl Listen {
    /// Where only this computer reaches it.
    pub const HERE: Listen = Listen {
        ip: Ipv4Addr::LOCALHOST,
        port: 0,
        find: false,
    };
}

impl Default for Listen {
    fn default() -> Listen {
        Listen {
            ip: Ipv4Addr::UNSPECIFIED,
            port: proto::PORT,
            find: true,
        }
    }
}

struct Service {
    server: Server,
    finder: Option<Finder>,
}

pub struct Hub {
    state: Mutex<State>,
    /// Something is to be shown, or all is over.
    wake: Condvar,
    pub store: Store,
    pub desktop: Box<dyn Desktop>,
    listen: Listen,
    identity: OnceLock<(Identity, bool)>,
    service: Mutex<Option<Service>>,
    probes: Mutex<HashSet<Address>>,
}

impl Hub {
    /// Before the first use it does nothing: the person has not seen yet what it is.
    pub fn new(store: Store, desktop: Box<dyn Desktop>, listen: Listen) -> Arc<Hub> {
        let kept = store.settings();
        let known = kept.is_some();
        let settings = kept.unwrap_or_default();
        let state = State {
            settings,
            used: known,
            ..State::default()
        };
        let hub = Arc::new(Hub {
            state: Mutex::new(state),
            wake: Condvar::new(),
            store,
            desktop,
            listen,
            identity: OnceLock::new(),
            service: Mutex::new(None),
            probes: Mutex::default(),
        });
        let own = hub.clone();
        std::thread::spawn(move || own.paint());
        if known {
            hub.tend();
        }
        hub
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes something, and has it shown soon.
    pub fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.state();
        let out = change(&mut state);
        state.dirty = true;
        self.wake.notify_all();
        out
    }

    pub(crate) fn save_settings(&self, state: &mut State) {
        state.unsaved = !self.store.keep(&state.settings);
        state.used = true;
        if state.unsaved {
            state.tell(&UNSAVED);
        }
    }

    /// Until something changes, or for this long.
    pub fn wait(&self, most: Duration) -> MutexGuard<'_, State> {
        let waited = self.wake.wait_timeout(self.state(), most);
        waited.unwrap_or_else(PoisonError::into_inner).0
    }

    pub fn identity(&self) -> Option<&Identity> {
        if self.identity.get().is_none() {
            let _ = self.identity.set(self.store.load_identity()?);
        }
        self.identity.get().map(|(identity, _)| identity)
    }

    /// What this device says of itself; none while nobody could reach it.
    pub fn info(&self) -> Option<Info> {
        let service = self.service.lock();
        let service = service.unwrap_or_else(PoisonError::into_inner);
        let port = service.as_ref()?.server.port;
        drop(service);
        self.info_at(port)
    }

    pub fn info_at(&self, port: u16) -> Option<Info> {
        Some(Info {
            alias: self.state().settings.alias.clone(),
            version: proto::VERSION.into(),
            device_model: Some("Windows".into()),
            device_type: Some("desktop".into()),
            fingerprint: self.identity()?.fingerprint(),
            port,
            protocol: "https".into(),
            download: false,
            announce: None,
        })
    }

    /// Listens while the window is open, and without it as long as files are taken; not otherwise.
    pub fn tend(self: &Arc<Hub>) {
        let service = self.service.lock();
        let mut service = service.unwrap_or_else(PoisonError::into_inner);
        let wanted = {
            let state = self.state();
            state.settings.receive || state.desk.is_some()
        };
        if !wanted {
            *service = None;
        } else if service.is_none() {
            let started = Server::start(self, self.listen).ok();
            let problem = started.is_none();
            *service = started.map(|server| Service {
                server,
                finder: None,
            });
            // Its thread asks for the port that was just taken.
            drop(service);
            if self.listen.find && !problem {
                let finder = Finder::start(self).ok();
                let service = self.service.lock();
                let mut service = service.unwrap_or_else(PoisonError::into_inner);
                if let Some(service) = &mut *service {
                    service.finder = finder;
                }
            }
            self.change(|state| {
                state.deaf = problem;
                state.temporary_identity = self.identity.get().is_some_and(|(_, saved)| !saved);
            });
        }
    }

    /// The person chose the plug-in in FinalTools, whose panel is the window if it is `hosted`.
    pub fn open(self: &Arc<Hub>, host: Remote, hosted: bool) {
        self.change(|state| {
            state.hosted = hosted;
            state.apart = hosted && host.takes_settings();
            // From here on the plug-in was used.
            state.dark = Some(host.dark());
            // With the window at once: without one all would be over.
            state.host = Some(host);
            self.save_settings(state);
            state.raise();
        });
        self.tend();
        self.look(false);
    }

    /// The window was closed.
    pub fn unwatched(self: &Arc<Hub>) {
        self.change(|state| {
            if state.desk.is_none() {
                state.search = None;
            }
        });
        self.tend();
    }

    /// Ends everything that is on its way.
    pub fn quit(&self) {
        // First: the panel goes too, and what is in it is not to come up at the corner of the screen now.
        self.state().over = true;
        let service = self.service.lock();
        *service.unwrap_or_else(PoisonError::into_inner) = None;
        let mut state = self.state();
        state.host = None;
        for transfer in &state.transfers {
            transfer.stop.stop();
        }
        self.wake.notify_all();
        drop(state);
        self.desktop.over();
    }

    /// Shows what changes until the end.
    fn paint(self: Arc<Hub>) {
        let mut shown = (Scene::default(), 0);
        // What the page of the settings said last.
        let mut said = None;
        // When a card goes by itself.
        let mut due: Option<Instant> = None;
        let mut state = self.state();
        while !state.over {
            let now = Instant::now();
            if state.dirty || due.is_some_and(|due| due <= now) {
                state.dirty = false;
                due = state.tidy(now);
                let picks = state.picks();
                let next = (desk::scene(&state), picks.count);
                state.rest(&next.0);
                let sheet = state.sheet.clone().map(|to| (to, page::page(&state)));
                drop(state);
                if let Some((to, page)) = &sheet {
                    if said.as_ref() != Some(page) {
                        to.settings(page.clone());
                    }
                }
                said = sheet.map(|s| s.1);
                if next != shown {
                    self.desktop.show(&next.0, &picks, &self);
                    shown = next;
                }
                std::thread::sleep(FRAME);
                state = self.state();
            } else {
                let most = due.map_or(Duration::from_secs(3600), |due| due - now);
                let waited = self.wake.wait_timeout(state, most);
                state = waited.unwrap_or_else(PoisonError::into_inner).0;
            }
        }
    }

    /// Looks for devices: those that answer, and when there is none, or with `all`, at every address of the network.
    pub fn look(self: &Arc<Hub>, all: bool) {
        if !self.listen.find {
            return;
        }
        let begun = self.change(|state| {
            if state.looking() {
                return None;
            }
            let search = state.number();
            state.search = Some(search);
            state.heard.clear();
            let known: Vec<Address> = state.devices.iter().map(|d| d.at).collect();
            Some((search, known))
        });
        let Some((search, known)) = begun else { return };
        // The network may not pass on what is told to all.
        for at in known {
            self.probe(at);
        }
        {
            let service = self.service.lock();
            let service = service.unwrap_or_else(PoisonError::into_inner);
            if let Some(finder) = service.as_ref().and_then(|s| s.finder.as_ref()) {
                finder.announce(self);
            }
        }
        let hub = self.clone();
        std::thread::spawn(move || {
            // Nobody waits for it any more, or another one is on.
            let given_up = || hub.state().search != Some(search);
            std::thread::sleep(ANSWERS);
            if !given_up() && (all || hub.state().heard.is_empty()) {
                scan(&hub, &given_up);
            }
            hub.change(|state| {
                if state.search == Some(search) {
                    state.search = None;
                    // The others left, or are in another network. One that something is on its way to stays, or there
                    // would be no place to cancel it or to give its PIN.
                    let State {
                        devices,
                        heard,
                        transfers,
                        ..
                    } = state;
                    devices.retain(|d| heard.contains(&d.id) || busy(transfers, d));
                }
            });
        });
    }

    /// Asks a device who it is, on a thread, unless it is being asked already.
    pub fn probe(self: &Arc<Hub>, at: Address) {
        let mut probes = self.probes.lock().unwrap_or_else(PoisonError::into_inner);
        if probes.len() >= MAX_PROBES || !probes.insert(at) {
            return;
        }
        drop(probes);
        let hub = self.clone();
        std::thread::spawn(move || {
            let _ = hub.ask_who(at);
            let mut probes = hub.probes.lock().unwrap_or_else(PoisonError::into_inner);
            probes.remove(&at);
        });
    }

    /// As [`Hub::probe`], on this thread and with TLS or without, whichever the device speaks. Whether there is one.
    pub fn meet(self: &Arc<Hub>, ip: IpAddr, port: u16) -> bool {
        self.add_at(ip, port).is_some()
    }

    /// None if nobody answered, otherwise whether the device is in the list.
    pub(crate) fn add_at(&self, ip: IpAddr, port: u16) -> Option<bool> {
        let at = |secure| Address { ip, port, secure };
        self.ask_who(at(true)).or_else(|| self.ask_who(at(false)))
    }

    fn ask_who(&self, at: Address) -> Option<bool> {
        let mut client = Client::new(self.identity()?, at, None, Arc::default());
        let body = serde_json::to_vec(&self.info()?).unwrap_or_default();
        let answer = client.ask("register", Load::Json(body), Some(SOON));
        let answer = answer.ok().filter(|a| a.status == 200)?;
        let mut who = serde_json::from_slice::<Info>(&answer.body).ok()?;
        // What it has shown counts, and not what it says.
        if let Some(shown) = &client.who {
            who.fingerprint.clone_from(shown);
        }
        Some(self.remember(&who, at))
    }

    /// A device is there, at this address.
    pub fn seen(&self, who: &Info, at: Address) {
        self.remember(who, at);
    }

    fn remember(&self, who: &Info, at: Address) -> bool {
        let own = self.identity().map(Identity::fingerprint);
        let fingerprint = clean(&who.fingerprint, 128);
        if fingerprint.is_empty() || own.as_ref() == Some(&fingerprint) {
            return false;
        }
        let alias = Some(clean(&who.alias, 40)).filter(|a| !a.is_empty());
        let alias = alias.unwrap_or_else(|| at.ip.to_string());
        let model = clean(who.device_model.as_deref().unwrap_or_default(), 40);
        let look = Look::of(who.device_type.as_deref(), &model);
        self.change(|state| {
            // One without TLS can say that it is anybody, so it never takes the place of one with.
            let same = |d: &&mut Device| d.fingerprint == fingerprint && d.at.secure == at.secure;
            if let Some(device) = state.devices.iter_mut().find(same) {
                (device.alias, device.model, device.at) = (alias, model, at);
                device.look = look;
                state.heard.insert(device.id);
            } else {
                if state.devices.len() >= MAX_DEVICES {
                    // One that did not answer lately makes room.
                    let State {
                        devices,
                        heard,
                        transfers,
                        ..
                    } = state;
                    let gone = |d: &Device| !heard.contains(&d.id) && !busy(transfers, d);
                    let Some(old) = devices.iter().position(gone) else {
                        return false;
                    };
                    devices.remove(old);
                }
                let id = state.number();
                state.heard.insert(id);
                state.devices.push(Device {
                    id,
                    alias,
                    model,
                    look,
                    at,
                    fingerprint,
                });
            }
            true
        })
    }

    /// Sends it, on a thread. `batch` is what it is sent as. `again` is the transfer this takes up once more, with the PIN
    /// that was asked for.
    pub fn send(
        self: &Arc<Hub>,
        device: Device,
        cargo: Cargo,
        batch: u64,
        again: Option<(u64, String)>,
    ) {
        let total = match &cargo {
            Cargo::Files(items) => items.iter().fold(0u64, |sum, i| sum.saturating_add(i.size)),
            Cargo::Text(text) => text.len() as u64,
        };
        // Closing the window can release the listening port before the sender runs.
        let info = self.info();
        let (id, stop) = self.change(|state| {
            let id = match &again {
                Some((id, _)) => *id,
                None => state.add(Transfer::new(true, &device.alias, cargo.what(), total)),
            };
            let stop: Arc<Stop> = Arc::default();
            if let Some(transfer) = state.transfer(id) {
                transfer.stage = Stage::Waiting;
                transfer.stop = stop.clone();
                transfer.batch = batch;
                transfer.moved.store(0, Ordering::Relaxed);
                transfer.job = Some((device.clone(), cargo.clone()));
            }
            (id, stop)
        });
        let (hub, pin) = (self.clone(), again.map(|(_, pin)| pin));
        std::thread::spawn(move || {
            let stage = hub.sent(id, &device, &cargo, pin.as_deref(), &stop, info);
            hub.change(|state| {
                let desk = state.desk.is_some();
                let Some(transfer) = state.transfer(id) else {
                    return;
                };
                transfer.session = None;
                // One that was given up says so already.
                if !transfer.stage.over() {
                    transfer.stage = stage;
                }
                let pin = matches!(transfer.stage, Stage::Pin(_));
                // There is no field for it anywhere else.
                if pin && !desk {
                    transfer.stage = Stage::Failed(PIN.into());
                }
                let (over, batch) = (transfer.stage.over(), transfer.batch);
                if over && !state.seen_at(&device, batch) {
                    state.follow(None, id, &device.alias, device.look, device.at.secure);
                }
            });
        });
    }

    fn sent(
        &self,
        id: u64,
        device: &Device,
        cargo: &Cargo,
        pin: Option<&str>,
        stop: &Arc<Stop>,
        info: Option<Info>,
    ) -> Stage {
        let failed = |why: Text| Stage::Failed(why.into());
        let (Some(identity), Some(info)) = (self.identity(), info) else {
            return failed(Text::new(
                "这台电脑现在没有连上网络",
                "This PC isn’t connected to a network",
            ));
        };
        let only = device.at.secure.then_some(device.fingerprint.as_str());
        let mut client = Client::new(identity, device.at, only, stop.clone());
        let files = offered(cargo);
        let body = serde_json::to_vec(&Offer { info, files }).unwrap_or_default();
        let path = match pin {
            Some(pin) => format!("prepare-upload?pin={}", encode(pin)),
            None => "prepare-upload".into(),
        };
        let answer = match client.ask(&path, Load::Json(body), None) {
            Ok(answer) => answer,
            Err(e) => return failed(why(e)),
        };
        let accepted =
            match answer.status {
                200 => serde_json::from_slice::<Accepted>(&answer.body),
                204 => return Stage::Done,
                401 => return Stage::Pin(pin.is_some()),
                403 => return failed(DECLINED),
                409 => {
                    return failed(Text::new(
                        "对方正忙着和别的设备传，稍后再试",
                        "The other device is busy with another transfer. Try again later",
                    ))
                }
                429 => return failed(Text::new(
                    "PIN 错的次数太多，对方暂时不接受",
                    "Too many incorrect PINs. The other device isn’t accepting any more for now",
                )),
                other => {
                    let why = || {
                        trf!(
                            "对方出错了（{other}）",
                            "Something went wrong on the other device ({other})"
                        )
                    };
                    return Stage::Failed(Both::of(why));
                }
            };
        drop(answer);
        let Ok(accepted) = accepted else {
            return failed(Text::new(
                "看不懂对方的回应",
                "Couldn’t understand the other device’s response",
            ));
        };
        let session = encode(&accepted.session_id);
        let end = |client: &mut Client| {
            let path = format!("cancel?sessionId={session}");
            let _ = client.ask(&path, Load::Nothing, Some(SOON));
        };
        // The person may want only some of them. The original selection is unchanged while we wait.
        let total = accepted.files.keys().try_fold(0u64, |sum, name| {
            Some(sum.saturating_add(cargo.offered_size(name)?))
        });
        let Some(total) = total.filter(|_| !accepted.files.is_empty()) else {
            end(&mut client);
            return failed(Text::new(
                "对方的回应不对，没有传任何文件",
                "The other device’s response wasn’t valid. No files were sent",
            ));
        };
        let moved = self.change(|state| {
            let transfer = state.transfer(id).filter(|t| !t.stage.over())?;
            transfer.stage = Stage::Moving;
            transfer.at_file = (1, accepted.files.len());
            transfer.session = Some((device.at.ip, accepted.session_id.clone()));
            transfer.total = total;
            Some(transfer.moved.clone())
        });
        let Some(moved) = moved else {
            return Stage::Cancelled;
        };
        // By their places, those that did not get there.
        let (mut lost, mut unsent) = (Vec::new(), false);
        for (at, (name, token)) in accepted.files.iter().enumerate() {
            self.change(|state| {
                if let Some(transfer) = state.transfer(id) {
                    transfer.at_file.0 = at + 1;
                }
            });
            let path = format!(
                "upload?sessionId={session}&fileId={}&token={}",
                encode(name),
                encode(token)
            );
            match self.upload(&mut client, &path, cargo, name, &moved) {
                Ok(200..=299) => {}
                // It no longer knows of the transfer.
                Ok(403 | 409) => {
                    lost.extend(accepted.files.keys().skip(at));
                    self.left_over(id, cargo, &lost, accepted.files.len());
                    return failed(CANCELLED);
                }
                Ok(_) => lost.push(name),
                Err(Failure::Changed) => {
                    lost.push(name);
                    unsent = true;
                }
                Err(_) if stop.stopped() => {
                    // By the other device, it can be tried again.
                    lost.extend(accepted.files.keys().skip(at));
                    self.left_over(id, cargo, &lost, accepted.files.len());
                    return Stage::Cancelled;
                }
                Err(e) => {
                    end(&mut client);
                    let left = accepted.files.len() - at;
                    lost.extend(accepted.files.keys().skip(at));
                    self.left_over(id, cargo, &lost, accepted.files.len());
                    let why = why(e);
                    return Stage::Failed(Both::of(
                        || trf!(zh: ("{why}，还有 {left} 个没有传完"), en: ("{why}. {} sent", lang::count(left, "file wasn’t", "files weren’t"))),
                    ));
                }
            }
        }
        if unsent {
            // It would wait for that file, and take nothing else meanwhile.
            end(&mut client);
        }
        self.left_over(id, cargo, &lost, accepted.files.len());
        match lost.len() {
            0 => Stage::Done,
            1 if accepted.files.len() == 1 => failed(Text::new("文件没有传过去：读不了，或者对方写不了", "The file wasn’t sent. It couldn’t be read here, or the other device couldn’t save it")),
            lost => Stage::Failed(Both::of(|| {
                trf!(zh: ("有 {lost} 个文件没有传过去，其余的传完了"), en: ("{} sent. The rest were", lang::count(lost, "file wasn’t", "files weren’t")))
            })),
        }
    }

    /// To try again is to send only what was wanted and did not get there. `all` is how many were wanted.
    fn left_over(&self, id: u64, cargo: &Cargo, lost: &[&String], all: usize) {
        let Cargo::Files(items) = cargo else { return };
        if lost.is_empty() || lost.len() == items.len() {
            return;
        }
        let of = |name: &&String| items.get(name.parse::<usize>().ok()?).cloned();
        let left: Vec<Item> = lost.iter().filter_map(of).collect();
        self.change(|state| {
            if let Some(transfer) = state.transfer(id) {
                // Of none that got there it is said that all of it failed.
                transfer.lost = if left.len() == all { 0 } else { left.len() };
                if let Some((_, cargo)) = &mut transfer.job {
                    *cargo = Cargo::Files(Arc::new(left));
                }
            }
        });
    }

    fn upload(
        &self,
        client: &mut Client,
        path: &str,
        cargo: &Cargo,
        name: &str,
        moved: &AtomicU64,
    ) -> Result<u16, Failure> {
        let mut last = Instant::now();
        let mut tell = |bytes| {
            moved.fetch_add(bytes, Ordering::Relaxed);
            if last.elapsed() >= STEP {
                last = Instant::now();
                self.change(|_| ());
            }
        };
        let patience = Some(STORED);
        let answer = match cargo {
            Cargo::Text(text) => {
                let load = Load::File(&mut text.as_bytes(), text.len() as u64, &mut tell);
                client.ask(path, load, patience)
            }
            Cargo::Files(items) => {
                let at: usize = name.parse().map_err(|_| Failure::Changed)?;
                let item = items.get(at).ok_or(Failure::Changed)?;
                let mut open = std::fs::File::open(&item.path).map_err(|_| Failure::Changed)?;
                let same = open.metadata().is_ok_and(|m| m.len() == item.size);
                if !same {
                    return Err(Failure::Changed);
                }
                client.ask(path, Load::File(&mut open, item.size, &mut tell), patience)
            }
        };
        answer.map(|answer| answer.status)
    }

    /// The person wants no more of it. The other device is told.
    pub fn cancel(self: &Arc<Hub>, id: u64) {
        let told = self.change(|state| {
            let coming = state.slot.transfer() == Some(id);
            let back = coming.then(|| state.slot.take()).flatten();
            let transfer = state.transfer(id).filter(|t| !t.stage.over())?;
            transfer.stage = Stage::Cancelled;
            transfer.stop.stop();
            if back.is_some() {
                return back;
            }
            let (_, session) = transfer.session.take()?;
            let (device, _) = transfer.job.as_ref()?;
            let only = device.at.secure.then(|| device.fingerprint.clone());
            Some((device.at, only, session))
        });
        let Some((at, only, session)) = told else {
            return;
        };
        let hub = self.clone();
        std::thread::spawn(move || {
            let Some(identity) = hub.identity() else {
                return;
            };
            let mut client = Client::new(identity, at, only.as_deref(), Arc::default());
            let path = format!("cancel?sessionId={}", encode(&session));
            let _ = client.ask(&path, Load::Nothing, Some(SOON));
        });
    }

    /// The device something goes to wants no more of it.
    pub fn cancelled(&self, ip: IpAddr, session: &str) {
        self.change(|state| {
            let same = |t: &&mut Transfer| {
                matches!(&t.session, Some((at, of)) if *at == ip && of == session)
            };
            if let Some(transfer) = state.transfers.iter_mut().find(same) {
                transfer.stage = Stage::Failed(CANCELLED.into());
                transfer.stop.stop();
            }
        });
    }
}

/// Whether something is on its way to this device.
fn busy(transfers: &[Transfer], device: &Device) -> bool {
    let to = |t: &Transfer| t.job.as_ref().is_some_and(|(d, _)| d.same(device));
    transfers.iter().any(|t| t.out && !t.stage.over() && to(t))
}

/// The files as they are offered. Their ids are their places.
fn offered(cargo: &Cargo) -> BTreeMap<String, FileInfo> {
    let file = |id: usize, name: &str, size, kind: &str| FileInfo {
        id: id.to_string(),
        file_name: name.into(),
        size,
        file_type: kind.into(),
        sha256: None,
        preview: None,
        metadata: None,
    };
    let of = |(id, item): (usize, &Item)| {
        let at = item.path.metadata().and_then(|m| m.modified()).ok();
        let modified = at.and_then(written);
        FileInfo {
            metadata: modified.is_some().then_some(Times { modified }),
            ..file(id, &item.name, item.size, mime(&item.name))
        }
    };
    let all: Vec<FileInfo> = match cargo {
        Cargo::Files(items) => items.iter().enumerate().map(of).collect(),
        Cargo::Text(text) => {
            let name = format!("{}.txt", secret());
            let preview = (text.len() <= proto::MAX_MESSAGE).then(|| text.to_string());
            vec![FileInfo {
                preview,
                ..file(0, &name, text.len() as u64, "text/plain")
            }]
        }
    };
    all.into_iter().map(|f| (f.id.clone(), f)).collect()
}

fn why(e: Failure) -> Text {
    match e {
        Failure::Unreachable => Text::new("连不上：对方可能关了 LocalSend、锁屏了，或者换了网络", "Couldn’t connect. LocalSend may be closed on the other device, or the device may be locked or on another network"),
        Failure::Another => Text::new("这个地址现在是另一台设备，请重新搜索", "Another device has this address now. Search again"),
        Failure::Broken => Text::new("连接断了", "The connection was lost"),
        Failure::Changed => Text::new("文件变了，或者读不了", "The file changed or can’t be read"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exact_ids_in_the_offer_have_sizes() {
        let items = (0..12)
            .map(|i| Item {
                path: PathBuf::new(),
                name: format!("{i}.bin"),
                size: i,
            })
            .collect();
        for cargo in [Cargo::Files(Arc::new(items)), Cargo::Text("文字".into())] {
            let files = offered(&cargo);
            for (id, file) in &files {
                assert_eq!(cargo.offered_size(id), Some(file.size));
            }
            for id in [
                "",
                "00",
                "01",
                "+0",
                "+1",
                "-1",
                " 1",
                "12",
                "18446744073709551616",
            ] {
                assert_eq!(cargo.offered_size(id), None, "{id:?}");
            }
        }
        assert_eq!(Cargo::Text("文字".into()).offered_size("1"), None);
    }
}
