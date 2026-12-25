//! What the plug-in knows and does, whether or not there is a panel: the devices that are there, what goes to them and
//! comes from them, and the settings. Every thread works on the one [`State`]; none keeps it while it waits for a network.

use std::collections::{BTreeMap, HashSet};
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::ui::Tree;
use ft_plugin_guest::Remote;

use crate::client::{Address, Client, Failure, Load};
use crate::desktop::Desktop;
use crate::find::{scan, Finder};
use crate::http::{encode, Stop};
use crate::panel::{self, View};
use crate::proto::{self, clean, mime, written, Accepted, FileInfo, Info, Offer, Times};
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
/// How often the panel is drawn at most while something moves.
const FRAME: Duration = Duration::from_millis(120);
/// How long the devices have to answer before every address is asked.
const ANSWERS: Duration = Duration::from_millis(2500);
/// How long the note stays that something came.
const NOTE: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// This plug-in's own number for it.
    pub id: u64,
    pub alias: String,
    pub model: String,
    pub at: Address,
    /// What it has shown with TLS. Without, only what it says.
    pub fingerprint: String,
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
    fn what(&self) -> String {
        match self {
            Cargo::Files(items) => what(items.len(), items.iter().map(|i| i.name.as_str())),
            Cargo::Text(_) => "文字".into(),
        }
    }
}

/// `照片.jpg`, or how many there are.
pub fn what<'a>(count: usize, mut names: impl Iterator<Item = &'a str>) -> String {
    match (count, names.next()) {
        (1, Some(name)) => clean(name, 60),
        (count, _) => format!("{count} 个文件"),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Somebody is asked whether they want it.
    Waiting,
    Moving,
    /// The other device wants a PIN; whether one was given that is not it.
    Pin(bool),
    Done,
    Failed(String),
}

impl Stage {
    pub fn over(&self) -> bool {
        matches!(self, Stage::Done | Stage::Failed(_))
    }
}

/// Something on its way, or that was.
#[derive(Debug)]
pub struct Transfer {
    pub id: u64,
    pub out: bool,
    pub who: String,
    pub what: String,
    pub total: u64,
    pub moved: Arc<AtomicU64>,
    pub since: Option<Instant>,
    pub stage: Stage,
    /// The first thing that was received.
    pub at: Option<PathBuf>,
    /// The text that was received.
    pub text: Option<Arc<str>>,
    pub stop: Arc<Stop>,
    /// What it was, to try again.
    pub job: Option<(Device, Cargo)>,
    /// The other device's name for it, once it has one.
    session: Option<(IpAddr, String)>,
}

impl Transfer {
    pub fn new(out: bool, who: &str, what: String, total: u64) -> Transfer {
        Transfer {
            id: 0,
            out,
            who: who.into(),
            what,
            total,
            moved: Arc::default(),
            since: None,
            stage: Stage::Waiting,
            at: None,
            text: None,
            stop: Arc::default(),
            job: None,
            session: None,
        }
    }
}

#[derive(Default)]
pub struct State {
    pub settings: Settings,
    pub devices: Vec<Device>,
    /// Those that were heard of since they were looked for last.
    heard: HashSet<u64>,
    /// The newest first.
    pub transfers: Vec<Transfer>,
    pub view: View,
    pub slot: Slot,
    /// The panel, while it is open, and what it shows.
    panel: Option<Remote>,
    drawn: Option<Tree>,
    dirty: bool,
    /// Counts the times a panel was opened or closed.
    pub panels: u64,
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

    pub fn has_panel(&self) -> bool {
        self.panel.is_some()
    }

    /// The panel as it is now, when it is not what is there already.
    pub fn draw(&mut self) {
        self.dirty = false;
        let Some(remote) = &self.panel else { return };
        let tree = panel::draw(self);
        if self.drawn.as_ref() != Some(&tree) {
            remote.ui(tree.clone());
            self.drawn = Some(tree);
        }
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
    /// Something is to be drawn, or the panel closed.
    wake: Condvar,
    pub store: Store,
    pub desktop: Box<dyn Desktop>,
    listen: Listen,
    identity: OnceLock<Identity>,
    service: Mutex<Option<Service>>,
    probes: Mutex<HashSet<Address>>,
    /// Counts the notes that something came: a newer one takes the place of the one before.
    notes: AtomicU64,
}

impl Hub {
    /// Before the first use it does nothing: the person has not seen yet what it is.
    pub fn new(store: Store, desktop: Box<dyn Desktop>, listen: Listen) -> Arc<Hub> {
        let kept = store.settings();
        let known = kept.is_some();
        let settings = kept.unwrap_or_default();
        let state = State {
            settings,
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
            notes: AtomicU64::new(0),
        });
        if known {
            hub.tend();
        }
        hub
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes something, and has the panel drawn soon.
    pub fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.state();
        let out = change(&mut state);
        state.dirty = true;
        self.wake.notify_all();
        out
    }

    pub fn identity(&self) -> Option<&Identity> {
        if self.identity.get().is_none() {
            let _ = self.identity.set(self.store.identity()?);
        }
        self.identity.get()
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

    /// Listens while a panel is open, and without one as long as files are taken; not otherwise.
    pub fn tend(self: &Arc<Hub>) {
        let service = self.service.lock();
        let mut service = service.unwrap_or_else(PoisonError::into_inner);
        let wanted = {
            let state = self.state();
            state.settings.receive || state.has_panel()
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
            self.change(|state| state.view.deaf = problem);
        }
    }

    pub fn open(self: &Arc<Hub>, remote: Remote) {
        let panel = {
            let mut state = self.state();
            let settings = state.settings.clone();
            // From here on the plug-in was used.
            self.store.keep(&settings);
            state.view = View::default();
            state.panel = Some(remote);
            state.drawn = None;
            state.panels += 1;
            state.panels
        };
        // A note is no longer needed.
        self.notes.fetch_add(1, Ordering::Relaxed);
        self.tend();
        self.state().draw();
        let hub = self.clone();
        std::thread::spawn(move || hub.paint(panel));
        self.look(false);
    }

    pub fn close(self: &Arc<Hub>) {
        self.change(|state| {
            state.panel = None;
            state.panels += 1;
            state.drawn = None;
            state.view = View::default();
        });
        self.tend();
    }

    /// Ends everything that is on its way.
    pub fn quit(&self) {
        let service = self.service.lock();
        *service.unwrap_or_else(PoisonError::into_inner) = None;
        let mut state = self.state();
        state.panel = None;
        for transfer in &state.transfers {
            transfer.stop.stop();
        }
        self.wake.notify_all();
    }

    fn is_open(&self, panel: u64) -> bool {
        let state = self.state();
        state.has_panel() && state.panels == panel
    }

    /// Draws one panel until it is closed.
    fn paint(&self, panel: u64) {
        let mut state = self.state();
        while state.has_panel() && state.panels == panel {
            if state.dirty {
                state.draw();
                drop(state);
                std::thread::sleep(FRAME);
                state = self.state();
            } else {
                let waited = self.wake.wait(state);
                state = waited.unwrap_or_else(PoisonError::into_inner);
            }
        }
    }

    /// Looks for devices: those that answer, and when there is none, or with `all`, at every address of the network.
    pub fn look(self: &Arc<Hub>, all: bool) {
        if !self.listen.find {
            return;
        }
        let panel = self.change(|state| {
            if state.view.looking {
                return None;
            }
            state.view.looking = true;
            state.heard.clear();
            let known: Vec<Address> = state.devices.iter().map(|d| d.at).collect();
            Some((state.panels, known))
        });
        let Some((panel, known)) = panel else { return };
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
            std::thread::sleep(ANSWERS);
            if hub.is_open(panel) && (all || hub.state().heard.is_empty()) {
                scan(&hub, &|| !hub.is_open(panel));
            }
            hub.change(|state| {
                // Another panel looks for itself.
                if state.has_panel() && state.panels == panel {
                    state.view.looking = false;
                    // The others left, or are in another network.
                    let State { devices, heard, .. } = state;
                    devices.retain(|d| heard.contains(&d.id));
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
            hub.ask_who(at);
            let mut probes = hub.probes.lock().unwrap_or_else(PoisonError::into_inner);
            probes.remove(&at);
        });
    }

    /// As [`Hub::probe`], on this thread and with TLS or without, whichever the device speaks. Whether there is one.
    pub fn meet(self: &Arc<Hub>, ip: IpAddr, port: u16) -> bool {
        let at = |secure| Address { ip, port, secure };
        self.ask_who(at(true)) || self.ask_who(at(false))
    }

    fn ask_who(&self, at: Address) -> bool {
        let (Some(identity), Some(info)) = (self.identity(), self.info()) else {
            return false;
        };
        let mut client = Client::new(identity, at, None, Arc::default());
        let body = serde_json::to_vec(&info).unwrap_or_default();
        let answer = client.ask("register", Load::Json(&body), Some(SOON));
        let Some(answer) = answer.ok().filter(|a| a.status == 200) else {
            return false;
        };
        let Ok(mut who) = serde_json::from_slice::<Info>(&answer.body) else {
            return false;
        };
        // What it has shown counts, and not what it says.
        if let Some(shown) = &client.who {
            who.fingerprint.clone_from(shown);
        }
        self.seen(&who, at);
        true
    }

    /// A device is there, at this address.
    pub fn seen(&self, who: &Info, at: Address) {
        let own = self.identity().map(Identity::fingerprint);
        let fingerprint = clean(&who.fingerprint, 128);
        if fingerprint.is_empty() || own.as_ref() == Some(&fingerprint) {
            return;
        }
        let alias = Some(clean(&who.alias, 40)).filter(|a| !a.is_empty());
        let alias = alias.unwrap_or_else(|| at.ip.to_string());
        let model = clean(who.device_model.as_deref().unwrap_or_default(), 40);
        self.change(|state| {
            // One without TLS can say that it is anybody, so it never takes the place of one with.
            let same = |d: &&mut Device| d.fingerprint == fingerprint && d.at.secure == at.secure;
            if let Some(device) = state.devices.iter_mut().find(same) {
                (device.alias, device.model, device.at) = (alias, model, at);
                state.heard.insert(device.id);
            } else {
                if state.devices.len() >= MAX_DEVICES {
                    // One that did not answer lately makes room.
                    let State { devices, heard, .. } = state;
                    let Some(old) = devices.iter().position(|d| !heard.contains(&d.id)) else {
                        return;
                    };
                    devices.remove(old);
                }
                let id = state.number();
                state.heard.insert(id);
                state.devices.push(Device {
                    id,
                    alias,
                    model,
                    at,
                    fingerprint,
                });
            }
        });
    }

    /// Sends it, on a thread. `again` is the transfer this takes up once more, with the PIN that was asked for.
    pub fn send(self: &Arc<Hub>, device: Device, cargo: Cargo, again: Option<(u64, String)>) {
        let total = match &cargo {
            Cargo::Files(items) => items.iter().fold(0u64, |sum, i| sum.saturating_add(i.size)),
            Cargo::Text(text) => text.len() as u64,
        };
        let (id, stop) = self.change(|state| {
            let id = match &again {
                Some((id, _)) => *id,
                None => state.add(Transfer::new(true, &device.alias, cargo.what(), total)),
            };
            let stop: Arc<Stop> = Arc::default();
            if let Some(transfer) = state.transfer(id) {
                transfer.stage = Stage::Waiting;
                transfer.stop = stop.clone();
                transfer.moved.store(0, Ordering::Relaxed);
                transfer.job = Some((device.clone(), cargo.clone()));
            }
            (id, stop)
        });
        let (hub, pin) = (self.clone(), again.map(|(_, pin)| pin));
        std::thread::spawn(move || {
            let stage = hub.sent(id, &device, &cargo, pin.as_deref(), &stop);
            hub.change(|state| {
                let Some(transfer) = state.transfer(id) else {
                    return;
                };
                transfer.session = None;
                // One that was given up says so already.
                if !transfer.stage.over() {
                    transfer.stage = stage;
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
    ) -> Stage {
        let failed = |why: &str| Stage::Failed(why.into());
        let (Some(identity), Some(info)) = (self.identity(), self.info()) else {
            return failed("这台电脑现在没有连上网络");
        };
        let only = device.at.secure.then_some(device.fingerprint.as_str());
        let mut client = Client::new(identity, device.at, only, stop.clone());
        let files = offered(cargo);
        let offer = Offer { info, files };
        let body = serde_json::to_vec(&offer).unwrap_or_default();
        let path = match pin {
            Some(pin) => format!("prepare-upload?pin={}", encode(pin)),
            None => "prepare-upload".into(),
        };
        let answer = match client.ask(&path, Load::Json(&body), None) {
            Ok(answer) => answer,
            Err(e) => return failed(why(e)),
        };
        let accepted = match answer.status {
            200 => serde_json::from_slice::<Accepted>(&answer.body),
            204 => return Stage::Done,
            401 => return Stage::Pin(pin.is_some()),
            403 => return failed("对方没有接收"),
            409 => return failed("对方正忙着和别的设备传，稍后再试"),
            429 => return failed("PIN 错的次数太多，对方暂时不接受"),
            other => return failed(&format!("对方出错了（{other}）")),
        };
        let Ok(accepted) = accepted else {
            return failed("看不懂对方的回应");
        };
        let end = |client: &mut Client| {
            let path = format!("cancel?sessionId={}", encode(&accepted.session_id));
            let _ = client.ask(&path, Load::Nothing, Some(SOON));
        };
        let known = |name: &String| offer.files.contains_key(name);
        if accepted.files.is_empty() || !accepted.files.keys().all(known) {
            end(&mut client);
            return failed("对方的回应不对，没有传任何文件");
        }
        let moved = self.change(|state| {
            let transfer = state.transfer(id).filter(|t| !t.stage.over())?;
            transfer.stage = Stage::Moving;
            transfer.since = Some(Instant::now());
            transfer.session = Some((device.at.ip, accepted.session_id.clone()));
            // The person may want only some of them.
            let wanted = |file: &FileInfo| accepted.files.contains_key(&file.id);
            let sizes = offer.files.values().filter(|f| wanted(f)).map(|f| f.size);
            transfer.total = sizes.fold(0, u64::saturating_add);
            Some(transfer.moved.clone())
        });
        let Some(moved) = moved else {
            return failed("已取消");
        };
        let (mut lost, mut unsent) = (0, false);
        for (at, (name, token)) in accepted.files.iter().enumerate() {
            let Some(file) = offer.files.get(name) else {
                continue;
            };
            let session = encode(&accepted.session_id);
            let path = format!(
                "upload?sessionId={session}&fileId={}&token={}",
                encode(name),
                encode(token)
            );
            match self.upload(&mut client, &path, cargo, file, &moved) {
                Ok(200..=299) => {}
                // It no longer knows of the transfer.
                Ok(403 | 409) => return failed("对方取消了"),
                Ok(_) => lost += 1,
                Err(Failure::Changed) => (lost, unsent) = (lost + 1, true),
                Err(_) if stop.stopped() => return failed("已取消"),
                Err(e) => {
                    end(&mut client);
                    let left = accepted.files.len() - at;
                    return failed(&format!("{}，还有 {left} 个没有传完", why(e)));
                }
            }
        }
        if unsent {
            // It would wait for that file, and take nothing else meanwhile.
            end(&mut client);
        }
        match lost {
            0 => Stage::Done,
            1 if accepted.files.len() == 1 => failed("文件没有传过去：读不了，或者对方写不了"),
            lost => failed(&format!("有 {lost} 个文件没有传过去，其余的传完了")),
        }
    }

    fn upload(
        &self,
        client: &mut Client,
        path: &str,
        cargo: &Cargo,
        file: &FileInfo,
        moved: &AtomicU64,
    ) -> Result<u16, Failure> {
        let mut last = Instant::now();
        let mut tell = |bytes| {
            moved.fetch_add(bytes, Ordering::Relaxed);
            if last.elapsed() >= FRAME {
                last = Instant::now();
                self.change(|_| ());
            }
        };
        let patience = Some(STORED);
        let answer = match cargo {
            Cargo::Text(text) => {
                let load = Load::File(&mut text.as_bytes(), file.size, &mut tell);
                client.ask(path, load, patience)
            }
            Cargo::Files(items) => {
                let at: usize = file.id.parse().map_err(|_| Failure::Changed)?;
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
            transfer.stage = Stage::Failed("已取消".into());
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
                transfer.stage = Stage::Failed("对方取消了".into());
                transfer.stop.stop();
            }
        });
    }

    /// Something came whole. With a panel it is seen there.
    pub fn arrived(self: &Arc<Hub>, who: &str, what: &str, at: &Path) {
        if self.state().has_panel() {
            return;
        }
        let (hub, who, what, at) = (
            self.clone(),
            who.to_string(),
            what.to_string(),
            at.to_owned(),
        );
        std::thread::spawn(move || {
            let note = hub.notes.fetch_add(1, Ordering::Relaxed) + 1;
            let by = Instant::now() + NOTE;
            let mut gone = || Instant::now() >= by || hub.notes.load(Ordering::Relaxed) != note;
            if hub.desktop.arrived(&who, &what, &mut gone) {
                hub.desktop.reveal(&at);
            }
        });
    }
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

fn why(e: Failure) -> &'static str {
    match e {
        Failure::Unreachable => "连不上：对方可能关了 LocalSend、锁屏了，或者换了网络",
        Failure::Another => "这个地址现在是另一台设备，请重新搜索",
        Failure::Broken => "连接断了",
        Failure::Changed => "文件变了，或者读不了",
    }
}
