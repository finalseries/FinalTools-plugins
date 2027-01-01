//! The window's side of the hub: what is chosen to be sent, what the person does there and at the cards, and the picture of
//! it all ([`scene`]) that goes to the process with the windows.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lang::{tr, trf, Text};

use crate::both::Both;
use crate::desktop::Picks;
use crate::hub::{self, Cargo, Device, Hub, Item, Stage, State, Transfer};
use crate::proto::{clean, Offer, MAX_FILES, PORT};
use crate::scene::{
    Act, Answer, Board, Card, Face, Friend, Look, Meeting, Peer, PeerState, Pick, Scene,
};
use crate::settings::folder;

/// Transfers that may be on their way at once.
const MOST: usize = 20;
/// Characters of a path.
const PATH: usize = 120;
/// Names in a question.
const NAMED: usize = 3;
/// Cards at once.
const CARDS: usize = 5;
/// How long a card stays that says that all went well.
const NOTE: Duration = Duration::from_secs(10);

/// One file or folder that was chosen, and the files it stands for.
#[derive(Debug)]
struct Picked {
    pick: Pick,
    items: Items,
}

#[derive(Debug)]
enum Items {
    Loose(Vec<Item>),
    Folder(Arc<Vec<Item>>),
}

impl Picked {
    fn files(&self) -> &[Item] {
        match &self.items {
            Items::Loose(items) => items,
            Items::Folder(items) => items,
        }
    }
}

/// What only matters while the window is open.
#[derive(Debug, Default)]
pub struct Desk {
    /// Which window it is.
    id: u64,
    raised: u64,
    picked: Vec<Picked>,
    picks: Picks,
    words: String,
    /// A text it opened with.
    begun: (u64, String),
    /// Another number for each other thing to be sent: what was sent before says nothing of this one.
    pub batch: u64,
    /// How many times folders are being read.
    reading: usize,
    meeting: Meeting,
    /// Which address it was that was typed last.
    asked: u64,
    note: Option<Both>,
}

impl Desk {
    /// What would be sent now: the files, or else the text.
    fn cargo(&self) -> Option<Cargo> {
        match self.picked.as_slice() {
            [] => (!self.words.trim().is_empty()).then(|| Cargo::Text(self.words.as_str().into())),
            [Picked {
                items: Items::Folder(items),
                ..
            }] => Some(Cargo::Files(items.clone())),
            picked => {
                let items = picked.iter().flat_map(Picked::files).cloned();
                Some(Cargo::Files(Arc::new(items.collect())))
            }
        }
    }
}

/// Something at the corner of the screen.
#[derive(Debug)]
pub struct Note {
    pub id: u64,
    who: String,
    look: Look,
    secure: bool,
    about: About,
    until: Option<Instant>,
    /// It could not be shown, or was no longer: it waits for the next thing that is.
    waits: bool,
}

#[derive(Debug)]
pub enum About {
    /// What the person says to it, once they do.
    Question(Question, Option<Answer>),
    Transfer(u64),
    Text(Arc<str>),
}

/// The first few names on the card, with the totals for the whole offer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    names: Vec<String>,
    count: usize,
    size: u64,
}

impl Question {
    pub fn new(offer: &Offer) -> Self {
        let files = &offer.files;
        let names = files.values().take(NAMED).map(|f| f.file_name.clone());
        let sizes = files.values().map(|f| f.size);
        Self {
            names: names.collect(),
            count: files.len(),
            size: sizes.fold(0, u64::saturating_add),
        }
    }
}

/// A path as a person reads it, its end rather than its beginning.
fn path(path: &Path) -> String {
    let whole = path.display().to_string();
    let count = whole.chars().count();
    if count <= PATH {
        return clean(&whole, PATH);
    }
    let end: String = whole.chars().skip(count - PATH + 1).collect();
    format!("…{}", clean(&end, PATH))
}

fn part(t: &Transfer) -> f32 {
    let moved = t.moved.load(Ordering::Relaxed).min(t.total);
    let part = match t.total {
        0 => 1.,
        total => (moved as f64 / total as f64).clamp(0., 1.),
    };
    // Less is not to be seen, and would be sent.
    ((part * 1000.).floor() / 1000.) as f32
}

impl State {
    /// There is a window from now on, and in the front. The panel is the one it was, if that was closed only just before:
    /// FinalTools closes it also when the plug-in is chosen once more.
    pub fn raise(&mut self) {
        let raised = self.number();
        self.show_again();
        let left = self.left.take();
        let desk = self.desk.get_or_insert_with(|| {
            left.unwrap_or_else(|| Desk {
                id: raised,
                batch: raised,
                ..Desk::default()
            })
        });
        desk.raised = raised;
    }

    fn words(&mut self, text: String, launcher: bool) {
        let batch = self.number();
        let Some(desk) = &mut self.desk else { return };
        if launcher {
            desk.begun = (batch, text.clone());
        }
        desk.words = text;
        // Under files it waits, and what was sent of those still stands.
        if desk.picked.is_empty() {
            desk.batch = batch;
        }
    }

    /// The devices, and how it goes with what has this number.
    pub fn peers(&self, batch: u64) -> Vec<Peer> {
        let of = |d: &Device| Peer {
            id: d.id,
            name: d.alias.clone(),
            model: d.model.clone(),
            look: d.look,
            secure: d.at.secure,
            state: self.peer_state(d, batch),
        };
        self.devices.iter().map(of).collect()
    }

    fn peer_state(&self, device: &Device, batch: u64) -> PeerState {
        let to = |t: &&Transfer| t.job.as_ref().is_some_and(|(d, _)| d.same(device));
        let counts = |t: &&Transfer| !t.stage.over() || t.batch == batch;
        // The newest are first.
        let mut all = self.transfers.iter().filter(|t| t.out).filter(to);
        let Some(t) = all.find(counts) else {
            return PeerState::Idle;
        };
        let id = t.id;
        match &t.stage {
            Stage::Waiting => PeerState::Waiting(id),
            Stage::Moving => PeerState::Moving {
                id,
                at: t.at_file,
                part: part(t),
            },
            Stage::Pin(wrong) => PeerState::Pin { id, wrong: *wrong },
            Stage::Done => PeerState::Done,
            // The person knows.
            Stage::Cancelled => PeerState::Idle,
            Stage::Failed(why) => PeerState::Failed {
                id,
                some: t.lost > 0,
                short: match t.lost {
                    0 if why.is(hub::DECLINED) => tr!("没有接收 · 重试", "Declined · Retry").into(),
                    0 => tr!("没有发送 · 重试", "Not sent · Retry").into(),
                    lost => trf!("{lost} 个失败 · 重试", "{lost} failed · Retry"),
                },
                why: why.to_string(),
            },
        }
    }

    /// Another address is asked for: its number.
    pub fn asks(&mut self) -> u64 {
        let asked = self.number();
        if let Some(desk) = &mut self.desk {
            desk.asked = asked;
        }
        asked
    }

    /// How it goes with that address, unless another one was asked for meanwhile, or the window is another.
    pub fn met(&mut self, asked: u64, how: Meeting) {
        if let Some(desk) = self.desk.as_mut().filter(|d| d.asked == asked) {
            desk.meeting = how;
        }
    }

    /// Whether another card finds room. A question and what comes always do: there is one at a time.
    pub fn crowded(&self) -> bool {
        let text = |n: &&Note| matches!(n.about, About::Text(_));
        self.notes.iter().filter(text).count() >= CARDS - 2
    }

    pub fn put(&mut self, who: &str, look: Look, secure: bool, about: About) -> u64 {
        let id = self.number();
        self.show_again();
        self.notes.push(Note {
            id,
            who: who.into(),
            look,
            secure,
            about,
            until: None,
            waits: false,
        });
        while self.notes.len() > CARDS {
            let over = |n: &Note| match n.about {
                About::Transfer(id) => {
                    let mut all = self.transfers.iter();
                    all.all(|t| t.id != id || t.stage.over())
                }
                _ => false,
            };
            let Some(old) = self.notes.iter().position(over) else {
                break;
            };
            self.notes.remove(old);
        }
        id
    }

    /// There is something to be shown: what waits for that is shown with it.
    pub fn show_again(&mut self) {
        self.notes.iter_mut().for_each(|n| n.waits = false);
    }

    pub fn note(&mut self, id: u64) -> Option<&mut Note> {
        self.notes.iter_mut().find(|n| n.id == id)
    }

    /// The question's card says from now on how it goes with the transfer it became, or there is a new one for it.
    pub fn follow(
        &mut self,
        card: Option<u64>,
        transfer: u64,
        who: &str,
        look: Look,
        secure: bool,
    ) {
        match card.and_then(|id| self.note(id)) {
            Some(note) => note.about = About::Transfer(transfer),
            None => _ = self.put(who, look, secure, About::Transfer(transfer)),
        }
    }

    /// Takes away the cards that are over. When the next one is.
    pub fn tidy(&mut self, now: Instant) -> Option<Instant> {
        let transfers = &self.transfers;
        self.notes.retain_mut(|note| {
            if let About::Transfer(id) = note.about {
                match transfers.iter().find(|t| t.id == id).map(|t| &t.stage) {
                    None | Some(Stage::Cancelled) => return false,
                    Some(Stage::Done) => _ = note.until.get_or_insert(now + NOTE),
                    _ => {}
                }
            }
            note.until.is_none_or(|until| until > now)
        });
        self.notes.iter().filter_map(|n| n.until).min()
    }

    pub fn picks(&self) -> Picks {
        self.desk
            .as_ref()
            .map_or_else(Picks::default, |d| d.picks.clone())
    }

    fn picked(&mut self) {
        let batch = self.number();
        if let Some(desk) = &mut self.desk {
            desk.batch = batch;
            desk.picks = Picks {
                count: batch,
                all: Arc::new(desk.picked.iter().map(|p| p.pick.clone()).collect()),
            };
        }
    }

    fn card(&self, note: &Note) -> Option<Card> {
        if note.waits {
            return None;
        }
        let face = match &note.about {
            About::Question(q, None) => Face::Ask {
                names: q.names.iter().map(|n| clean(n, 40)).collect(),
                count: q.count,
                size: q.size,
            },
            About::Question(_, Some(Answer::No)) => return None,
            // It is about to become a transfer.
            About::Question(q, Some(_)) => Face::Coming {
                transfer: 0,
                what: hub::files(q.count),
                part: 0.,
            },
            About::Text(text) => Face::Text(text.to_string()),
            About::Transfer(id) => {
                let t = self.transfers.iter().find(|t| t.id == *id)?;
                let (what, out, at) = (t.what.to_string(), t.out, t.at.clone());
                match &t.stage {
                    Stage::Done => Face::Over { what, out, at },
                    Stage::Failed(why) => Face::Broken {
                        why: why.to_string(),
                        out,
                        at,
                    },
                    Stage::Cancelled => return None,
                    _ => Face::Coming {
                        transfer: t.id,
                        what,
                        part: part(t),
                    },
                }
            }
        };
        Some(Card {
            id: note.id,
            who: note.who.clone(),
            look: note.look,
            secure: note.secure,
            face,
        })
    }
}

/// All of it is in one language, though another may be chosen meanwhile.
pub fn scene(state: &State) -> Scene {
    lang::with(lang::current(), || scene_in_language(state))
}

fn scene_in_language(state: &State) -> Scene {
    let settings = &state.settings;
    let mut board = state.desk.as_ref().map(|desk| Board {
        raised: desk.raised,
        hosted: state.hosted,
        apart: state.apart,
        cards: Vec::new(),
        alias: settings.alias.clone(),
        receive: settings.receive,
        folder: path(&folder(settings)),
        usual: settings.folder.is_none(),
        trusted: settings
            .trusted
            .iter()
            .map(|t| Friend {
                fingerprint: t.fingerprint.clone(),
                alias: clean(&t.alias, 40),
            })
            .collect(),
        peers: state.peers(desk.batch),
        looking: state.looking(),
        reading: desk.reading > 0,
        deaf: state.deaf,
        note: desk.note.as_deref().map(str::to_string).or_else(|| {
            if state.unsaved {
                Some(hub::UNSAVED.into())
            } else if state.temporary_identity {
                Some(tr!("设备身份未能保存，重新启动后其他设备可能需要重新确认。", "Couldn’t save this PC’s identity. After a restart, other devices may need to confirm it again.").into())
            } else {
                None
            }
        }),
        words: desk.begun.clone(),
        meeting: desk.meeting.clone(),
    });
    let mut cards: Vec<Card> = state.notes.iter().filter_map(|n| state.card(n)).collect();
    if let Some(board) = board.as_mut().filter(|_| state.hosted && state.seen) {
        board.cards = std::mem::take(&mut cards);
    }
    Scene {
        dark: state.dark,
        language: lang::tag().into(),
        board,
        cards,
    }
}

/// What was found at the places a person chose.
#[derive(Default)]
struct Found {
    picked: Vec<(PathBuf, String, bool, Vec<Item>)>,
    count: usize,
    /// There were more than can be sent.
    more: bool,
    /// Files and folders that could not be read, or are not gone into.
    left: usize,
}

/// The files at these places, and those in the folders among them.
fn collect(places: Vec<PathBuf>) -> Found {
    fn add(path: &Path, name: String, deep: usize, items: &mut Vec<Item>, found: &mut Found) {
        // Not what a link leads to: it may be a folder that this one is in.
        let about = match path.symlink_metadata() {
            Ok(about) if about.is_file() || (about.is_dir() && deep < crate::names::DEEPEST) => {
                about
            }
            _ => return found.left += 1,
        };
        if about.is_file() {
            if found.count >= MAX_FILES {
                return found.more = true;
            }
            found.count += 1;
            let (path, size) = (path.into(), about.len());
            return items.push(Item { path, name, size });
        }
        let Ok(entries) = std::fs::read_dir(path) else {
            return found.left += 1;
        };
        let mut within: Vec<PathBuf> = Vec::new();
        for entry in entries {
            match entry {
                Ok(entry) => within.push(entry.path()),
                Err(_) => found.left += 1,
            }
        }
        within.sort();
        for path in within {
            if found.more {
                break;
            }
            let own = path.file_name().unwrap_or_default().to_string_lossy();
            // Transfers keep these names, so allocate just the bytes they need.
            let child = [name.as_str(), "/", &own].concat();
            add(&path, child, deep + 1, items, found);
        }
    }
    let mut found = Found::default();
    for path in places {
        if found.more {
            break;
        }
        // A drive has no name.
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        let name = name.unwrap_or_else(|| tr!("磁盘", "Drive").into());
        let mut items = Vec::new();
        let folder = path.is_dir();
        add(&path, name.clone(), 1, &mut items, &mut found);
        if !items.is_empty() {
            found.picked.push((path, name, folder, items));
        }
    }
    found
}

/// An address as a person types it, with a port or without.
fn typed_address(text: &str) -> Option<(std::net::IpAddr, u16)> {
    // One language: as a Chinese keyboard has them.
    let text = text.trim().replace('：', ":").replace('。', ".");
    if let Ok(at) = text.parse::<std::net::SocketAddrV4>() {
        return Some(((*at.ip()).into(), at.port()));
    }
    Some((text.parse::<std::net::Ipv4Addr>().ok()?.into(), PORT))
}

impl Hub {
    /// Opens the window, or brings it to the front.
    pub fn open_window(self: &Arc<Hub>) {
        self.change(State::raise);
        self.tend();
        self.look(false);
    }

    /// The window that is open now is closed.
    pub fn close(self: &Arc<Hub>) {
        self.change(State::close_desk);
        self.unwatched();
    }

    /// What was typed in FinalTools after the keyword is what the window has to send.
    pub fn typed(&self, text: String) {
        if text.trim().is_empty() {
            return;
        }
        self.change(|state| state.words(text, true));
    }

    /// What the person did in the window or at a card. What needs a while goes to a thread.
    pub fn act(self: &Arc<Hub>, act: Act) {
        let quiet = matches!(
            act,
            Act::Dismiss(_) | Act::Answer(..) | Act::Rested | Act::Seen(_)
        );
        if !quiet {
            self.change(|state| {
                if let Some(desk) = &mut state.desk {
                    desk.note = None;
                }
            });
        }
        match act {
            Act::Closed(raised) => {
                let still = |state: &State| state.desk.as_ref().is_some_and(|d| d.raised == raised);
                self.change(|state| {
                    if still(state) {
                        state.close_desk();
                    }
                });
                self.unwatched();
            }
            Act::Rested => self.change(|state| state.left = None),
            Act::Seen(seen) => self.change(|state| state.seen = seen),
            Act::Take(paths) => {
                if let Some(read) = self.prepare_take(paths) {
                    std::thread::spawn(read);
                }
            }
            Act::Remove(id) => self.change(|state| {
                if let Some(desk) = &mut state.desk {
                    desk.picked.retain(|p| p.pick.id != id);
                }
                state.picked();
            }),
            Act::Clear => self.change(|state| {
                if let Some(desk) = &mut state.desk {
                    desk.picked.clear();
                }
                state.picked();
            }),
            Act::Words(words) => self.change(|state| state.words(words, false)),
            Act::Send(device) => {
                let cargo = {
                    let state = self.state();
                    let desk = state.desk.as_ref();
                    desk.and_then(|d| Some((d.cargo()?, d.batch)))
                };
                if let Some((cargo, batch)) = cargo {
                    let sent = self.send_to(device, cargo, batch);
                    self.say(sent.err());
                }
            }
            Act::Cancel(id) => self.cancel(id),
            Act::Again(id) => {
                let again = self.again(id);
                self.say(again.err());
            }
            Act::Pin(id, pin) => self.go_on(id, pin.trim()),
            Act::Look => self.look(true),
            Act::Meet(address) => self.meet_at(&address),
            Act::Name(name) => self.change(|state| {
                state.settings.name(&name);
                self.save_settings(state);
            }),
            Act::Receive(on) => {
                self.change(|state| {
                    state.settings.receive = on;
                    self.save_settings(state);
                });
                self.tend();
            }
            Act::Folder(folder) => self.change(|state| {
                state.settings.folder = folder;
                self.save_settings(state);
            }),
            Act::Forget(fingerprint) => self.change(|state| {
                let trusted = &mut state.settings.trusted;
                trusted.retain(|t| t.fingerprint != fingerprint);
                self.save_settings(state);
            }),
            Act::Answer(id, answer) => self.change(|state| {
                let Some(note) = state.note(id) else { return };
                let secure = note.secure;
                if let About::Question(_, said @ None) = &mut note.about {
                    // One that has not shown who it is cannot be known again.
                    *said = Some(match answer {
                        Answer::Always if !secure => Answer::Yes,
                        answer => answer,
                    });
                }
            }),
            Act::Dismiss(id) => self.change(|state| {
                let question = |n: &Note| matches!(n.about, About::Question(..));
                state.notes.retain(|n| n.id != id || question(n));
            }),
        }
    }

    fn say(&self, note: Option<Both>) {
        if note.is_some() {
            self.change(|state| {
                if let Some(desk) = &mut state.desk {
                    desk.note = note;
                }
            });
        }
    }

    /// The windows are gone, and nobody closed them: whatever they asked is answered with no. A text is kept, since its sender
    /// was told that it is here; to show it at once might go on for ever.
    pub fn front_gone(self: &Arc<Hub>) {
        self.change(|state| {
            // The panel is not theirs.
            if state.desk.is_some() && !state.hosted {
                state.close_desk();
                state.tell(tr!("互传窗口没能打开，或者中途关掉了，请再打开一次", "The LocalSend Transfer window didn’t open or closed unexpectedly. Open it again"));
            }
            state.notes.retain_mut(|note| {
                note.waits = true;
                matches!(note.about, About::Text(_))
            });
        });
        self.unwatched();
    }

    /// Asks over whatever is on the screen, until there is an answer or `gone` says that nobody waits for one. The answer,
    /// and the card's number.
    pub fn ask(
        &self,
        who: &str,
        look: Look,
        secure: bool,
        question: Question,
        gone: &mut dyn FnMut() -> bool,
    ) -> (Answer, u64) {
        let about = About::Question(question, None);
        let id = self.change(|state| state.put(who, look, secure, about));
        let answer = loop {
            if gone() {
                break Answer::No;
            }
            let mut state = self.wait(Duration::from_millis(100));
            match state.note(id).map(|n| &n.about) {
                Some(About::Question(_, None)) => {}
                Some(About::Question(_, Some(answer))) => break *answer,
                _ => break Answer::No,
            }
        };
        if answer == Answer::No {
            self.drop_note(id);
        }
        (answer, id)
    }

    pub fn drop_note(&self, id: u64) {
        self.change(|state| state.notes.retain(|n| n.id != id));
    }

    /// Bind the selection to this window before a worker reads the files.
    pub(crate) fn prepare_take(
        self: &Arc<Hub>,
        places: Vec<PathBuf>,
    ) -> Option<impl FnOnce() + Send + 'static> {
        if places.is_empty() {
            return None;
        }
        let window = self.change(|state| {
            let desk = state.desk.as_mut()?;
            desk.reading += 1;
            Some(desk.id)
        })?;
        let hub = self.clone();
        Some(move || {
            let found = collect(places);
            hub.change(|state| {
                // Another window starts with nothing chosen.
                if state.desk.as_ref().is_some_and(|d| d.id == window) {
                    state.took(found);
                } else if state.left.as_ref().is_some_and(|d| d.id == window) {
                    std::mem::swap(&mut state.desk, &mut state.left);
                    state.took(found);
                    std::mem::swap(&mut state.desk, &mut state.left);
                }
            });
        })
    }

    fn meet_at(self: &Arc<Hub>, typed: &str) {
        let asked = self.change(State::asks);
        let meeting = move |hub: &Hub, how| hub.change(|state| state.met(asked, how));
        let Some((ip, port)) = typed_address(typed) else {
            let why = Text::new("这不是 IP 地址。它像 192.168.1.20，在对方的 LocalSend 里能看到。", "That isn’t an IP address. An IP address looks like 192.168.1.20. You can find it in LocalSend on the other device.");
            return meeting(self, Meeting::Failed(why.into()));
        };
        meeting(self, Meeting::Asking);
        let hub = self.clone();
        std::thread::spawn(move || {
            let how = match hub.add_at(ip, port) {
                Some(true) => Meeting::Met(hub.state().number()),
                Some(false) => {
                    Meeting::Failed(Text::new("设备未能加入，请检查是否为本机或设备列表已满。", "Couldn’t add the device. Check whether it’s this PC or the device list is full.").into())
                }
                None => Meeting::Failed(Both::of(|| trf!("{ip} 没有回应。请看对方有没有打开 LocalSend。", "No response from {ip}. Make sure LocalSend is open on the other device."))),
            };
            meeting(&hub, how);
        });
    }

    /// Sends to the device with this number, or says why not.
    pub fn send_to(self: &Arc<Hub>, id: u64, cargo: Cargo, batch: u64) -> Result<(), Both> {
        let device = {
            let state = self.state();
            state.room()?;
            let device = state.devices.iter().find(|d| d.id == id).cloned();
            device.ok_or(Text::new(
                "这台设备已经不在了，请重新搜索。",
                "This device is no longer available. Search again.",
            ))?
        };
        self.send(device, cargo, batch, None);
        Ok(())
    }

    /// Goes on with this PIN.
    fn go_on(self: &Arc<Hub>, id: u64, pin: &str) {
        let job = {
            let mut state = self.state();
            let waits = |t: &&mut Transfer| matches!(t.stage, Stage::Pin(_));
            let transfer = state.transfer(id).filter(waits);
            transfer.and_then(|t| Some((t.job.clone()?, t.batch)))
        };
        if let Some(((device, cargo), batch)) = job.filter(|_| !pin.is_empty()) {
            self.send(device, cargo, batch, Some((id, pin.into())));
        }
    }

    /// Tries it once more, with what is still to be sent.
    fn again(self: &Arc<Hub>, id: u64) -> Result<(), Both> {
        let found = {
            let mut state = self.state();
            state.room()?;
            let over = |t: &&mut Transfer| t.stage.over();
            let job = state.transfer(id).filter(over);
            let job = job.and_then(|t| Some((t.job.clone()?, t.batch)));
            job.map(|((device, cargo), batch)| {
                // It may have another address by now.
                let now = state.devices.iter().find(|d| d.same(&device)).cloned();
                (now.unwrap_or(device), cargo, batch)
            })
        };
        if let Some((device, cargo, batch)) = found {
            self.change(|state| state.transfers.retain(|t| t.id != id));
            self.send(device, cargo, batch, None);
        }
        Ok(())
    }
}

impl State {
    fn close_desk(&mut self) {
        let desk = self.desk.take();
        if self.hosted {
            let batch = self.number();
            self.left = desk.map(|desk| Desk {
                // What was typed is not in FinalTools' box any more.
                words: String::new(),
                batch: match desk.picked.is_empty() {
                    true => batch,
                    false => desk.batch,
                },
                meeting: Meeting::None,
                asked: 0,
                note: None,
                ..desk
            });
        }
        for transfer in &mut self.transfers {
            if matches!(transfer.stage, Stage::Pin(_)) {
                transfer.stage = Stage::Failed(hub::PIN.into());
            }
        }
    }

    /// Whether another transfer can begin now, or why not.
    fn room(&self) -> Result<(), Both> {
        let count = self.transfers.iter().filter(|t| !t.stage.over()).count();
        if count < MOST {
            return Ok(());
        }
        Err(Both::of(|| {
            trf!("同时最多传 {MOST} 项，等其中一项结束再发。", "You can have up to {MOST} transfers at a time. Wait for one to finish, then send again.")
        }))
    }

    fn took(&mut self, found: Found) {
        let Found {
            mut picked,
            mut more,
            left,
            ..
        } = found;
        let numbers: Vec<u64> = picked.iter().map(|_| self.number()).collect();
        let Some(desk) = &mut self.desk else { return };
        desk.reading = desk.reading.saturating_sub(1);
        let all = desk.picked.iter().flat_map(Picked::files);
        let before = desk.picked.len();
        let mut had: HashSet<PathBuf> = all.map(|i| i.path.clone()).collect();
        for (_, _, _, items) in &mut picked {
            items.retain(|i| {
                let new = !had.contains(&i.path);
                more |= new && had.len() >= MAX_FILES;
                new && had.len() < MAX_FILES && had.insert(i.path.clone())
            });
        }
        // Release the copied paths before trimming the lists that transfers can keep.
        drop(had);
        for ((path, name, folder, mut items), id) in picked.into_iter().zip(numbers) {
            if items.is_empty() {
                continue;
            }
            let pick = Pick {
                id,
                path,
                name: clean(&name, PATH),
                size: items.iter().fold(0u64, |sum, i| sum.saturating_add(i.size)),
                files: folder.then_some(items.len()),
            };
            let items = if folder {
                items.shrink_to_fit();
                Items::Folder(Arc::new(items))
            } else {
                Items::Loose(items)
            };
            desk.picked.push(Picked { pick, items });
        }
        let most = || trf!(zh: ("一次最多发送 {MAX_FILES} 个文件，其余的没有加进来。"), en: ("You can send up to {} at a time. The rest weren’t added.", lang::count(MAX_FILES, "file", "files")));
        let away = || match left {
            1 => trf!(
                "有 {left} 项没有加进来：读不了，是链接，或者文件夹套得太深。",
                "{left} item wasn’t added. It can’t be read, is a link, or is nested too deeply."
            ),
            _ => {
                trf!(zh: ("有 {left} 项没有加进来：读不了，是链接，或者文件夹套得太深。"), en: ("{} weren’t added. They can’t be read, are links, or are nested too deeply.", lang::count(left, "item", "items")))
            }
        };
        desk.note = match (more, left > 0) {
            (false, false) => None,
            (true, false) => Some(Both::of(most)),
            (false, true) => Some(Both::of(away)),
            (true, true) => Some(Both::of(|| [most(), away()].join(lang::gap()))),
        };
        // Otherwise there is nothing else to be sent than before.
        if desk.picked.len() > before {
            self.picked();
        }
    }
}
