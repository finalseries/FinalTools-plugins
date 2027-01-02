//! 音乐, a FinalTools plug-in: what a Roon Server on the local network is playing, its transport, zones and
//! volumes, without Roon's own program open.
//!
//! Or, when the person switched to it, YouTube, played on this computer ([`tube`]).
//!
//! This computer can be one of the server's speakers as well ([`here`]).
//!
//! It has a window of its own ([`app`], [`window`]). One thread speaks with the server as long as that is open
//! ([`link::Link`]) and tells the [`player::Player`] what it heard, which the window draws and hands back what the person
//! wants. Once a server let it in, that thread goes on without the window, for the strip over FinalTools' input box
//! ([`strip`]), and for the media keys ([`session`]). Without either there are only the hotkeys the person set ([`away`]). It
//! speaks with nothing but Roon Servers, the ones that answer on the local network ([`sood`]) or the one at the address the
//! person typed; and with lrclib.net for the words of what plays, unless the person switched them off ([`lyrics`]). With YouTube
//! as the source it speaks with that, and no server is looked for ([`source`]).

#![cfg(windows)]
#![deny(unsafe_code)]

// The server of the tests is shared with `tests/host.rs`, which knows this crate by its name.
#[cfg(test)]
extern crate self as roon;
#[cfg(test)]
#[path = "../tests/core/mod.rs"]
mod core;

pub mod air;
pub mod app;
pub mod away;
pub mod blocks;
pub mod browse;
pub mod cast;
mod chinese;
mod claude;
pub mod ext;
pub mod finder;
pub mod here;
pub mod kept;
pub mod keys;
pub mod link;
pub mod lyrics;
pub mod moo;
#[allow(unsafe_code)]
mod net;
pub mod page;
pub mod phrase;
pub mod player;
pub mod queue;
mod rest;
mod session;
#[allow(unsafe_code)]
mod smtc;
pub mod socket;
pub mod sood;
pub mod source;
#[allow(unsafe_code)]
pub mod stage;
pub mod strip;
pub mod tube;
#[allow(unsafe_code)]
mod win;
pub mod window;
pub mod zones;

use std::hash::{BuildHasher, Hasher, RandomState};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ft_plugin_guest::core::protocol::{Level, RecordOutcome, RequestId, SaveOutcome, ToPlugin};
use ft_plugin_guest::core::settings::{Page, Value};
use ft_plugin_guest::core::strip::Act;
use ft_plugin_guest::core::ui::Event;
use ft_plugin_guest::{Host, Plugin, Remote};
use lang::{tr, trf};

use app::Ask;
use away::{Hotkeys, Say, Times};
use kept::{Kept, Store};
use keys::{Keys, Press};
use link::{Desk, Input, News, Order, Way};
use player::Player;
use sood::Server;
use tube::Tools;
pub use win::ENDS;

/// How long the end waits for what the person pressed last; FinalTools gives two seconds.
const LAST: Duration = Duration::from_millis(500);
/// And for the window to go.
const DRAWN: Duration = Duration::from_millis(1200);
/// How long the end of Windows waits for what is not saved yet. It gives a program five seconds.
const SAVED: Duration = Duration::from_secs(2);
/// How long servers have to answer: the one used last, and any.
const FOR_ONE: Duration = Duration::from_millis(1500);
const FOR_ALL: Duration = Duration::from_millis(800);

/// Tells that there is something else to show.
pub type Bell = Arc<dyn Fn() + Send + Sync>;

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

/// The record, or what a hotkey saved after it: without a window the record cannot be.
fn newest(store: &Store, record: Kept) -> Kept {
    let away = store.latest().filter(|away| away.saved > record.saved);
    away.unwrap_or(record)
}

/// All of it but the window.
pub struct Engine {
    open: Option<Open>,
    store: Store,
    hotkeys: Arc<Mutex<Hotkeys>>,
    /// To the hotkeys' thread.
    away: Sender<Say>,
    /// The way to FinalTools, when there is to be a strip.
    strips: Option<Remote>,
    /// What the page of the settings shows, while it is looked at.
    sheet: Arc<Mutex<Option<Sheet>>>,
    /// An external source action is running; ignore further clicks until it ends.
    busy: Arc<AtomicBool>,
    /// The number of the last record that FinalTools was given.
    latest: Arc<AtomicU32>,
    /// The connection that is on its way out. It may save something yet.
    leaving: Option<Receiver<()>>,
}

/// The person looks at the settings.
struct Sheet {
    kept: Kept,
    /// Discovered external sources while settings are open.
    externals: Vec<ext::SourceSummary>,
    /// Configured Python path for the active external source.
    python: String,
    /// Last action status message shown on the settings page.
    status: Option<(bool, String)>,
    /// The hotkeys that another program has.
    taken: Vec<Press>,
    /// Whether the host keeps records.
    keeps: bool,
    remote: Remote,
    /// What is shown.
    told: Option<Page>,
}

impl Sheet {
    fn active_ext(&self) -> Option<&ext::SourceSummary> {
        let wanted = self.kept.ext.id.as_deref();
        wanted
            .and_then(|id| self.externals.iter().find(|s| s.id == id))
            .or_else(|| self.externals.first())
    }

    fn page(&mut self) -> Page {
        let active = self.active_ext().cloned();
        let status = self
            .status
            .as_ref()
            .map(|(wrong, text)| (*wrong, text.as_str()));
        let page = page::page(
            &self.kept,
            &self.taken,
            page::ExtPage {
                active: active.as_ref(),
                python: &self.python,
                status,
            },
        );
        self.told = Some(page.clone());
        page
    }

    /// Something else changed what it shows.
    fn tell(&mut self) {
        let before = self.told.take();
        let page = self.page();
        if before.as_ref() != Some(&page) {
            self.remote.settings(page);
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.close();
        let _ = self.away.send(Say::End);
    }
}

struct Open {
    running: Running,
    /// Closed when the thread has ended; and once more, for the hotkeys.
    over: Receiver<()>,
    gone: Receiver<()>,
    /// The window's, while there is one.
    bell: Arc<Mutex<Option<Bell>>>,
    /// Whether the host keeps records, and hands them out: only while the panel or the settings are open.
    keeps: Arc<AtomicBool>,
    /// And whether it does so for the panel.
    by_panel: bool,
}

/// What the window is for, while it is open.
#[derive(Clone)]
pub struct Running {
    pub player: Arc<Mutex<Player>>,
    pub orders: Sender<Input>,
}

/// What FinalTools hands over when the plug-in is chosen.
pub struct Begin {
    pub kept: Kept,
    /// Whether the host keeps records.
    pub keeps: bool,
    /// Whether the window has a place in FinalTools' panel.
    pub hosted: bool,
    pub remote: Remote,
}

pub(crate) fn lock<T>(own: &Mutex<T>) -> MutexGuard<'_, T> {
    own.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The thread's way out.
struct Out {
    player: Arc<Mutex<Player>>,
    remote: Remote,
    keeps: Arc<AtomicBool>,
    latest: Arc<AtomicU32>,
    store: Store,
    hotkeys: Arc<Mutex<Hotkeys>>,
    away: Sender<Say>,
    sheet: Arc<Mutex<Option<Sheet>>>,
}

impl Way for Out {
    fn tell(&mut self, news: News) {
        // The hotkeys may have waited for one of these.
        let known = matches!(
            news,
            News::Zones(_) | News::Found { .. } | News::Waiting { .. } | News::Refused(_)
        );
        lock(&self.player).news(news);
        if known {
            let _ = self.away.send(Say::Told);
        }
    }

    fn save(&mut self, kept: &Kept) -> bool {
        if self.keeps.load(Ordering::Relaxed) {
            let request = self.latest.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
            self.remote.save(RequestId(request), &kept.write());
        }
        let written = self.store.write(kept);
        if let Some(sheet) = &mut *lock(&self.sheet) {
            sheet.kept.clone_from(kept);
            sheet.tell();
        }
        written
    }

    fn keys(&mut self, keys: &Keys) -> Vec<Press> {
        let taken = lock(&self.hotkeys).set(keys);
        if let Some(sheet) = &mut *lock(&self.sheet) {
            sheet.taken.clone_from(&taken);
            sheet.tell();
        }
        taken
    }

    fn find(&mut self, wanted: Option<&str>) -> Vec<Server> {
        find(wanted)
    }
}

impl Engine {
    /// Works in this folder.
    pub fn new(folder: PathBuf, times: Times) -> Engine {
        let store = Store::new(folder);
        let away = away::start(store.clone(), times);
        let mut hotkeys = Hotkeys::new(away.clone());
        if let Some(kept) = store.read() {
            hotkeys.set(&kept.keys);
        }
        Engine {
            open: None,
            store,
            hotkeys: Arc::new(Mutex::new(hotkeys)),
            away,
            strips: None,
            sheet: Arc::default(),
            busy: Arc::default(),
            latest: Arc::default(),
            leaving: None,
        }
    }

    /// From now on what plays is shown over FinalTools' input box, also without a window, once a server let this in.
    pub fn stay(&mut self, remote: Remote) {
        self.strips = Some(remote.clone());
        if let Some(kept) = self.store.read().filter(Kept::may_connect) {
            self.begin(Begin {
                kept,
                keeps: false,
                hosted: false,
                remote,
            });
        }
    }

    /// For a window. Connects, unless it is already.
    pub fn open(&mut self, begin: Begin, bell: Bell) -> Running {
        let keeps = begin.keeps;
        if self.open.is_none() {
            self.begin(begin);
        }
        self.keeps(keeps);
        let open = self.open.as_ref().expect("it has begun");
        *lock(&open.bell) = Some(bell);
        lock(&open.running.player).watched = true;
        let _ = open.running.orders.send(Input::Order(Order::Now));
        open.running.clone()
    }

    /// What the window is for, while there is one.
    pub fn running(&self) -> Option<Running> {
        self.open.as_ref().map(|o| o.running.clone())
    }

    pub fn player(&self) -> Option<Arc<Mutex<Player>>> {
        self.open.as_ref().map(|o| o.running.player.clone())
    }

    /// The panel is closed and a window stays. The host takes a record only with a panel; the file has it, and is the newer one
    /// next time.
    pub fn panel_closed(&mut self) {
        self.keeps(false);
    }

    /// Whether the host takes a record for the panel. It does for the settings as well.
    fn keeps(&mut self, by_panel: bool) {
        let by_sheet = lock(&self.sheet).as_ref().is_some_and(|s| s.keeps);
        if let Some(open) = &mut self.open {
            open.by_panel = by_panel;
            open.keeps.store(by_panel || by_sheet, Ordering::Relaxed);
        }
    }

    /// The person looks at the settings from now on. `record` is what FinalTools has, if it keeps any.
    pub fn settings_opened(&mut self, record: Option<Kept>, remote: Remote) {
        let keeps = record.is_some();
        let kept = newest(&self.store, record.unwrap_or_default());
        let taken = match self.player() {
            Some(player) => lock(&player).keys().map(|k| k.1.clone()),
            None => None,
        };
        let taken = taken.unwrap_or_else(|| lock(&self.hotkeys).set(&kept.keys));
        let externals = ext::summaries(self.store.folder());
        let active_id = kept
            .ext
            .id
            .as_deref()
            .and_then(|id| externals.iter().find(|s| s.id == id))
            .or_else(|| externals.first())
            .map(|s| s.id.as_str());
        let python = active_id
            .map(|id| ext::python_text(self.store.folder(), id))
            .unwrap_or_default();
        *lock(&self.sheet) = Some(Sheet {
            kept,
            externals,
            python,
            status: None,
            taken,
            keeps,
            remote,
            told: None,
        });
        self.keeps(self.open.as_ref().is_some_and(|o| o.by_panel));
    }

    pub fn settings_closed(&mut self) {
        *lock(&self.sheet) = None;
        self.keeps(self.open.as_ref().is_some_and(|o| o.by_panel));
    }

    pub fn page(&self) -> Page {
        let mut sheet = lock(&self.sheet);
        sheet.as_mut().map_or_else(page::unknown, Sheet::page)
    }

    /// The person set a row there. With a player it is the player's, which saves it; what is shown of it is so from here on.
    pub fn set(&mut self, id: &str, value: &Value) -> Result<(), String> {
        let Some(mut kept) = lock(&self.sheet).as_ref().map(|s| s.kept.clone()) else {
            return Ok(());
        };
        let running = self.running();
        if let Some(running) = &running {
            let player = lock(&running.player);
            // The last of it may not be saved yet.
            (kept.look, kept.source) = (player.look(), player.source());
            if let Some((keys, _)) = player.keys() {
                kept.keys.clone_from(keys);
            }
        }
        let order = |order| {
            if let Some(running) = &running {
                lock(&running.player).order(order);
            }
        };
        let mut taken = None;
        if id == page::FORGET {
            if running.is_none() && !tube::forget(self.store.folder()) {
                return Err(tr!(
                    "没能删除听歌记录，请再试一次",
                    "Couldn’t delete the listening history. Try again."
                )
                .into());
            }
            order(Order::Forget);
            return Ok(());
        } else if id == page::EXT_PYTHON {
            let path = value.text().unwrap_or_default().trim().to_string();
            let active_id = lock(&self.sheet)
                .as_ref()
                .and_then(|s| s.active_ext().map(|e| e.id.clone()));
            let Some(active_id) = active_id else {
                return Ok(());
            };
            if !ext::set_python(self.store.folder(), &active_id, &path) {
                return Err(tr!(
                    "没能保存 Python 路径，请再试一次",
                    "Couldn’t save the Python path. Try again."
                )
                .into());
            }
            order(Order::ClearExtCache);
            if let Some(sheet) = &mut *lock(&self.sheet) {
                sheet.python = path;
                sheet.tell();
            }
            return Ok(());
        } else if id == page::EXT_RELOAD {
            let externals = ext::summaries(self.store.folder());
            let active_id = kept
                .ext
                .id
                .as_deref()
                .and_then(|id| externals.iter().find(|s| s.id == id))
                .or_else(|| externals.first())
                .map(|s| s.id.clone());
            let python = active_id
                .as_deref()
                .map(|id| ext::python_text(self.store.folder(), id))
                .unwrap_or_default();
            if let Some(running) = &running {
                lock(&running.player).news(News::External {
                    all: externals.clone(),
                    active: active_id.clone(),
                });
                lock(&running.player).order(Order::ReloadExt);
            }
            if let Some(sheet) = &mut *lock(&self.sheet) {
                let count = externals.len();
                sheet.externals = externals;
                sheet.python = python;
                sheet.status = Some((
                    false,
                    trf!(
                        "已重新加载，找到 {count} 个外部音源",
                        "Reloaded: found {count} external source(s)"
                    ),
                ));
                sheet.tell();
            }
            return Ok(());
        } else if let Some(action_id) = id.strip_prefix(page::EXT_ACTION_PREFIX) {
            let (source_id, label, terminal) = {
                let guard = lock(&self.sheet);
                let Some(sheet) = guard.as_ref() else {
                    return Ok(());
                };
                let Some(active) = sheet.active_ext() else {
                    return Ok(());
                };
                let Some(action) = active.actions.iter().find(|a| a.id == action_id) else {
                    return Ok(());
                };
                (
                    active.id.clone(),
                    action.display_label().to_string(),
                    action.terminal,
                )
            };
            if self.busy.swap(true, Ordering::AcqRel) {
                return Ok(());
            }
            if terminal {
                let (wrong, text) =
                    match ext::run_action(self.store.folder(), Some(&source_id), action_id) {
                        Ok(msg) => (false, msg),
                        Err(err) => (true, err),
                    };
                if let Some(sheet) = &mut *lock(&self.sheet) {
                    sheet.status = Some((wrong, text));
                    sheet.tell();
                }
                self.busy.store(false, Ordering::Release);
                return Ok(());
            }
            if let Some(sheet) = &mut *lock(&self.sheet) {
                sheet.status = Some((
                    false,
                    trf!("正在执行「{label}」，请稍等…", "Running “{label}”…"),
                ));
                sheet.tell();
            }
            let sheet = self.sheet.clone();
            let busy = self.busy.clone();
            let folder = self.store.folder().to_path_buf();
            let action_id = action_id.to_string();
            std::thread::spawn(move || {
                let (wrong, text) = match ext::run_action(&folder, Some(&source_id), &action_id) {
                    Ok(msg) => (false, msg),
                    Err(err) => (true, err),
                };
                let mut guard = lock(&sheet);
                if let Some(sheet) = guard.as_mut() {
                    sheet.status = Some((wrong, text));
                    sheet.tell();
                }
                drop(guard);
                busy.store(false, Ordering::Release);
            });
            return Ok(());
        } else if id == page::COMPAT {
            kept.tube.compat = value.on() == Some(true);
            order(Order::Compat(kept.tube.compat));
        } else if let Some(keys) = page::combos(&kept.keys, id, value) {
            kept.keys = keys?;
            match &running {
                Some(running) => lock(&running.player).set_keys(kept.keys.clone()),
                None => taken = Some(lock(&self.hotkeys).set(&kept.keys)),
            }
        } else if page::look(&mut kept.look, id, value) {
            if let Some(running) = &running {
                lock(&running.player).set_look(kept.look);
            }
        } else {
            return Ok(());
        }
        let saved = running.is_some() || self.keep(&mut kept);
        if let Some(sheet) = &mut *lock(&self.sheet) {
            sheet.kept = kept;
            if let Some(taken) = taken {
                sheet.taken = taken;
            }
        }
        match saved {
            true => Ok(()),
            false => Err(tr!("没有保存下来，重新启动后会恢复原状。请看看磁盘是不是满了", "The change wasn’t saved and will be lost after a restart. Check whether the disk is full.").into()),
        }
    }

    /// Without a player: what is remembered from now on.
    fn keep(&mut self, kept: &mut Kept) -> bool {
        if let Some(leaving) = self.leaving.take() {
            let _ = leaving.recv_timeout(LAST);
            // How loud it was, or where it was heard, may have been saved meanwhile.
            let last = self.store.latest().filter(|l| l.saved > kept.saved);
            if let Some(last) = last {
                let (look, keys) = (kept.look, std::mem::take(&mut kept.keys));
                let compat = kept.tube.compat;
                *kept = Kept { look, keys, ..last };
                kept.tube.compat = compat;
            }
        }
        kept.saved += 1;
        let sheet = lock(&self.sheet);
        if let Some(sheet) = sheet.as_ref().filter(|s| s.keeps) {
            let request = self.latest.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
            sheet.remote.save(RequestId(request), &kept.write());
        }
        self.store.write(kept)
    }

    /// The window is gone. What it was for goes with it, unless it is for the strip as well.
    pub fn window_closed(&mut self) {
        let (plays, signs) = self.player().map_or((false, false), |player| {
            let player = lock(&player);
            let signs = player.tube().is_some_and(|t| t.signing);
            (player.plays_here(), signs)
        });
        let connects = || self.store.read().is_some_and(|k| k.may_connect());
        // Who signs in just now is still to be heard of.
        let stays = signs || self.strips.is_some() && (plays || connects());
        // Without a panel the host takes no record; the file has it, and is the newer one next time.
        self.keeps(false);
        if !stays {
            self.leaving = self.close();
        } else if let Some(open) = &self.open {
            *lock(&open.bell) = None;
            let mut player = lock(&open.running.player);
            player.watched = false;
            player.take_pictures();
            // Nobody holds it any more.
            player.let_go();
        }
    }

    /// The interface is in another language. What is open tells its texts once more.
    pub fn relabel(&self) {
        if let Some(sheet) = &mut *lock(&self.sheet) {
            sheet.tell();
        }
        if let Some(player) = self.player() {
            lock(&player).relabel();
        }
    }

    /// The person did this on the strip.
    pub fn strip(&self, act: &Act) {
        if let Some(open) = &self.open {
            strip::did(&mut lock(&open.running.player), act);
        }
    }

    fn begin(&mut self, begin: Begin) {
        let Begin {
            kept,
            keeps,
            remote,
            ..
        } = begin;
        let ((alive, over), (alive_too, gone)) = (channel::<()>(), channel::<()>());
        let alive = (alive, alive_too);
        let (orders, inputs) = channel();
        let keeps = Arc::new(AtomicBool::new(keeps));
        let bell: Arc<Mutex<Option<Bell>>> = Arc::default();
        let ((ring, rings), (ring_too, rings_too)) = (channel(), channel());
        let (ring_keys, rings_keys) = channel();
        let (ring_screen, rings_screen) = channel();
        let window = bell.clone();
        let rung: Bell = Arc::new(move || {
            let _ = (ring.send(()), ring_too.send(()));
            let _ = (ring_keys.send(()), ring_screen.send(()));
            let window = lock(&window).clone();
            if let Some(window) = window {
                window();
            }
        });
        let mut player = Player::new(orders.clone(), rung);
        player.apart = remote.takes_settings();
        let newest_kept = newest(&self.store, kept.clone());
        player.looks(newest_kept.look);
        player.from(newest_kept.source);
        if self.strips.is_some() {
            player.want_covers();
        }
        let far = player.far();
        let player = Arc::new(Mutex::new(player));
        session::follow(player.clone(), rings_keys);
        if let Some(remote) = self.strips.clone() {
            strip::show(player.clone(), remote, rings);
            let folder = self.store.folder().to_path_buf();
            lyrics::follow(player.clone(), lyrics::internet(), folder, rings_too);
        }
        // The end waits for a TV that shows it to be told.
        let told = alive.0.clone();
        cast::follow(
            player.clone(),
            cast::dial(),
            cast::Times::default(),
            rings_screen,
            told,
        );
        let out = Out {
            player: player.clone(),
            remote: remote.clone(),
            keeps: keeps.clone(),
            latest: self.latest.clone(),
            store: self.store.clone(),
            hotkeys: self.hotkeys.clone(),
            away: self.away.clone(),
            sheet: self.sheet.clone(),
        };
        let (free, freed) = channel();
        let opened = Say::Opened(player.clone(), remote, free);
        let _ = self.away.send(opened);
        let (store, back) = (self.store.clone(), orders.clone());
        std::thread::spawn(move || {
            let _alive = alive;
            // The connection before this one may have saved something on its way out.
            let _ = freed.recv();
            let kept = newest(&store, kept);
            let folder = store.folder().to_path_buf();
            let mut desk = Desk::new(out, kept);
            desk.far = far;
            source::work(desk, &folder, &back, inputs, || Tools::new(&folder));
        });
        let running = Running { player, orders };
        self.open = Some(Open {
            running,
            over,
            gone,
            bell,
            keeps,
            by_panel: false,
        });
    }

    /// Saves what is not saved yet, as how loud it was made a moment ago, and goes on. Returns once that is done.
    fn save(own: &Mutex<Engine>) {
        let (done, saved) = channel();
        // Not locked while it waits: what is before it may need the engine.
        let sent = {
            let engine = lock(own);
            let open = engine.open.as_ref();
            open.is_some_and(|o| o.running.orders.send(Input::Save(done)).is_ok())
        };
        if sent {
            let _ = saved.recv_timeout(SAVED);
        }
    }

    /// Leaves the server. The other end is dropped once it did.
    pub fn close(&mut self) -> Option<Receiver<()>> {
        let open = self.open.take()?;
        lock(&open.running.player).close();
        let _ = self.away.send(Say::Closed(open.gone));
        let _ = open.running.orders.send(Input::Order(Order::Stop));
        Some(open.over)
    }
}

/// What FinalTools talks to, on a thread of its own.
pub struct Roon(Arc<Mutex<Engine>>);

impl Default for Roon {
    /// Made once, when the process starts, which is with FinalTools: the hotkeys work from here on, and nothing else tells
    /// that it is time for it. FinalTools has it work in the plug-in's own folder.
    fn default() -> Roon {
        let folder = std::env::current_dir().unwrap_or_default();
        let engine = Arc::new(Mutex::new(Engine::new(folder, Times::default())));
        let own = engine.clone();
        win::before_the_end(move || Engine::save(&own));
        Roon(engine)
    }
}

impl Plugin for Roon {
    fn started(&mut self, host: &mut Host) {
        lang::told(&host.language());
        // Without it there is nothing to stay connected for.
        if host.takes_strip() {
            lock(&self.0).stay(host.remote());
        }
    }

    fn language(&mut self, language: &str, _: &mut Host) {
        lang::told(language);
        lock(&self.0).relabel();
        app::ask(Ask::Language);
    }

    fn strip(&mut self, act: Act, _: &mut Host) {
        lock(&self.0).strip(&act);
    }

    fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
        match message {
            // A `close` comes before another `open`: the window stays.
            ToPlugin::Open { record, .. } => {
                let kept = match record {
                    Some(RecordOutcome::Data { .. }) => Kept::read(payload),
                    _ => Kept::default(),
                };
                let begin = Begin {
                    kept,
                    keeps: record.is_some(),
                    hosted: host.is_hosted(),
                    remote: host.remote(),
                };
                app::ask(Ask::Show(self.0.clone(), Box::new(begin), host.dark()));
            }
            ToPlugin::Saved { request, outcome } if !matches!(outcome, SaveOutcome::Saved) => {
                if lock(&self.0).latest.load(Ordering::Relaxed) == request.0 {
                    host.remote().notify(
                        tr!("FinalTools 未能保存音乐的设置，重新打开后可能恢复原状", "FinalTools couldn’t save the settings of Music. They may be as before the next time you open it"),
                        Level::Warning,
                    );
                }
            }
            // What was typed after the keyword.
            ToPlugin::Input { text } => app::ask(Ask::Search(text)),
            ToPlugin::Event {
                event: event @ Event::Key { .. },
            } => app::ask(Ask::Key(event)),
            // With a window of its own the panel was none.
            ToPlugin::Close if host.is_hosted() => app::ask(Ask::Leave),
            _ => {}
        }
    }

    fn settings_open(&mut self, record: Option<RecordOutcome>, bytes: &[u8], host: &mut Host) {
        let kept = match record {
            Some(RecordOutcome::Data { .. }) => Some(Kept::read(bytes)),
            Some(_) => Some(Kept::default()),
            None => None,
        };
        lock(&self.0).settings_opened(kept, host.remote());
    }

    fn settings(&mut self, _: &mut Host) -> Page {
        lock(&self.0).page()
    }

    fn changed(&mut self, id: &str, value: Value, _: &mut Host) -> Result<(), String> {
        lock(&self.0).set(id, &value)
    }

    fn settings_closed(&mut self, _: &mut Host) {
        lock(&self.0).settings_closed();
    }

    fn theme(&mut self, dark: bool, _: &mut Host) {
        app::ask(Ask::Theme(dark));
    }

    fn quit(&mut self, _: &mut Host) {
        let over = lock(&self.0).close();
        // With the window open the end may never come: see [`app`].
        let (done, bare) = channel();
        app::ask(Ask::End(done));
        if let Some(over) = over {
            let _ = over.recv_timeout(LAST);
        }
        let _ = bare.recv_timeout(DRAWN);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{zone, Core, Guest, ID, TOKEN};
    use crate::kept::Source;
    use ft_plugin_guest::core::protocol::FromPlugin;
    use ft_plugin_guest::core::strip::Strip;
    use ft_plugin_guest::sent;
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
            ..Kept::default()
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

    fn begin(kept: Option<Kept>) -> Begin {
        Begin {
            keeps: kept.is_some(),
            hosted: false,
            kept: kept.unwrap_or_default(),
            remote: Host::default().remote(),
        }
    }

    fn open(roon: &mut Engine, kept: Option<Kept>) -> Running {
        roon.open(begin(kept), Arc::new(|| ()))
    }

    /// Closes it and waits for the end.
    fn close(roon: &mut Engine) {
        assert_eq!(
            roon.close().unwrap().recv_timeout(Duration::from_secs(10)),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        );
    }

    /// Waits until there is a zone to show.
    fn until_shown(running: &Running) {
        let by = Instant::now() + Duration::from_secs(10);
        while lock(&running.player).live().is_none() {
            assert!(Instant::now() < by);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn say(roon: &Engine, press: Press) {
        roon.away.send(Say::Press(press, Instant::now())).unwrap();
    }

    #[test]
    fn a_hotkey_works_without_a_window_and_leaves_again() {
        let (folder, core) = (Folder::new(), Core::new());
        Store::new(folder.0.clone()).write(&kept(&core, keys()));
        let times = Times {
            idle: Duration::from_millis(1500),
            ..Times::default()
        };
        let roon = Engine::new(folder.0.clone(), times);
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
        // What the server gave anew is not lost, though there was no window to save the record.
        let newer = Store::new(folder.0.clone()).read().unwrap();
        assert_eq!(newer.saved, 7);
    }

    /// What FinalTools was given to keep since the last time.
    fn records() -> Vec<Kept> {
        let all = sent().into_iter();
        let saves = all.filter(|(m, _)| matches!(m, FromPlugin::Save { .. }));
        saves.map(|(_, record)| Kept::read(&record)).collect()
    }

    #[test]
    fn what_is_set_without_a_player_is_there_for_the_next() {
        let folder = Folder::new();
        let mut roon = Engine::new(folder.0.clone(), Times::default());
        let old = Kept {
            source: Source::YouTube,
            saved: 4,
            ..Kept::default()
        };
        roon.settings_opened(Some(old), Host::default().remote());
        assert_eq!(roon.page().check(0), Ok(()));
        sent();
        for (id, value) in [
            ("lyrics", Value::On(false)),
            ("compat", Value::On(true)),
            ("strip", Value::Chosen("classic".into())),
        ] {
            assert!(roon.page().takes(id, &value), "{id}");
            assert_eq!(roon.set(id, &value), Ok(()));
        }
        assert!(roon.running().is_none(), "nothing is connected to");
        let taste = folder.0.join("taste.bin");
        let late = tube::late(&folder.0);
        late();
        assert!(taste.exists());
        assert_eq!(roon.set("forget", &Value::Pressed), Ok(()));
        assert!(!taste.exists());
        late();
        assert!(!taste.exists(), "what was forgotten stays so");
        let kept = records().pop().unwrap();
        assert!(!kept.look.lyrics && kept.look.classic && kept.tube.compat);
        assert_eq!(kept.saved, 7);
        assert_eq!(Store::new(folder.0.clone()).read(), Some(kept.clone()));
        // A hotkey that cannot be is told, and nothing is saved.
        let wrong = roon.set("key.play", &Value::Text("ctrl+p".into()));
        assert!(wrong.is_err() && records().is_empty());
        roon.settings_closed();
        assert_eq!(roon.set("lyrics", &Value::On(true)), Ok(()));
        assert!(records().is_empty());
        assert_eq!(newest(&roon.store, Kept::default()), kept);
    }

    #[test]
    fn an_action_still_running_after_settings_reopen_is_ignored() {
        let folder = Folder::new();
        let source = folder.0.join("sources").join("demo");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            source.join("source.json"),
            r#"{"name":"Demo","command":["cmd"],"actions":[{"id":"check","label":"Check","mode":"check"}]}"#,
        )
        .unwrap();
        let mut roon = Engine::new(folder.0.clone(), Times::default());
        roon.settings_opened(None, Host::default().remote());
        assert!(!roon.busy.swap(true, Ordering::AcqRel));
        roon.settings_closed();
        roon.settings_opened(None, Host::default().remote());
        assert_eq!(roon.set("ext.action.check", &Value::Pressed), Ok(()));
        assert!(
            roon.busy.load(Ordering::Acquire),
            "reopening settings must not clear a running action"
        );
    }

    #[test]
    fn what_is_set_with_a_player_is_the_players_and_saved_without_a_panel() {
        let (folder, core) = (Folder::new(), Core::new());
        let mut roon = Engine::new(folder.0.clone(), Times::default());
        let kept = kept(&core, Keys::default());
        let running = open(&mut roon, Some(kept.clone()));
        let (_guest, _) = core.listener(zones());
        until_shown(&running);
        roon.panel_closed();
        roon.settings_opened(Some(kept), Host::default().remote());
        assert_eq!(roon.set("afar", &Value::On(true)), Ok(()));
        assert!(lock(&running.player).look().afar);
        assert!(lock(&running.player).apart, "the menus have none");
        let by = Instant::now() + Duration::from_secs(10);
        while !lock(&roon.sheet).as_ref().unwrap().kept.look.afar
            || !roon.store.latest().is_some_and(|k| k.look.afar)
        {
            assert!(Instant::now() < by, "the player saves it");
            std::thread::sleep(Duration::from_millis(5));
        }
        let keeps = |roon: &Engine| {
            let open = roon.open.as_ref().unwrap();
            open.keeps.load(Ordering::Relaxed)
        };
        assert!(keeps(&roon));
        // The panel and the settings each end without the other.
        roon.keeps(true);
        roon.settings_closed();
        assert!(keeps(&roon));
        roon.panel_closed();
        assert!(!keeps(&roon));
        close(&mut roon);
    }

    #[test]
    fn with_a_window_a_hotkey_is_the_players() {
        let (folder, core) = (Folder::new(), Core::new());
        let kept = Kept {
            output: Some("o2".into()),
            ..kept(&core, keys())
        };
        let store = Store::new(folder.0.clone());
        store.write(&kept);
        let mut roon = Engine::new(folder.0.clone(), Times::default());
        say(&roon, Press::Play);
        let (mut away, _) = core.listener(zones());
        assert_eq!(controlled(&mut away).1, "playpause");
        // The window's connects once that one has left. Its record is the older one.
        let old = Kept {
            shown: Some("o1".into()),
            output: Some("o1".into()),
            saved: 1,
            ..kept.clone()
        };
        let server = std::thread::spawn(move || {
            assert_eq!(away.next(), None);
            let (mut guest, _) = core.listener(zones());
            guest.asked("com.roonlabs.transport:2/subscribe_queue");
            let done = controlled(&mut guest);
            assert_eq!(guest.next(), None);
            (done, core)
        });
        let running = open(&mut roon, Some(old));
        until_shown(&running);
        say(&roon, Press::Play);
        std::thread::sleep(Duration::from_millis(200));
        close(&mut roon);
        let (done, core) = server.join().unwrap();
        assert_eq!(done, ("z2".into(), "playpause".into()));
        // And without one again.
        say(&roon, Press::Previous);
        let (mut away, _) = core.listener(zones());
        assert_eq!(controlled(&mut away).1, "previous");
    }

    #[test]
    fn how_loud_it_was_made_is_saved_before_windows_ends() {
        let folder = Folder::new();
        let kept = Kept {
            source: kept::Source::YouTube,
            saved: 5,
            ..Kept::default()
        };
        let engine = Engine::new(folder.0.clone(), Times::default());
        let engine = Arc::new(Mutex::new(engine));
        let own = engine.clone();
        win::before_the_end(move || Engine::save(&own));
        // Nothing is open yet, and nothing in the way.
        win::tests::windows_ends();
        let saved = || Store::new(folder.0.clone()).read();
        assert_eq!(saved(), None);

        let running = open(&mut lock(&engine), Some(kept));
        // Windows may be told to stay after all, so that there is a second time.
        for to in [20.0, 70.0] {
            let output = tube::OUTPUT.into();
            let louder = Order::Volume { output, to, ask: 1 };
            running.orders.send(Input::Order(louder)).unwrap();
            win::tests::windows_ends();
            assert_eq!(saved().unwrap().tube.volume, to);
        }
        // Once each: with nothing new there is nothing to save.
        win::tests::windows_ends();
        close(&mut lock(&engine));
        assert_eq!(saved().unwrap().saved, 7);
    }

    /// The next strip that is as it should be.
    fn strip(is: impl Fn(&Option<Box<Strip>>, &[u8]) -> bool) -> Option<Box<Strip>> {
        let by = Instant::now() + Duration::from_secs(10);
        loop {
            for (message, payload) in sent() {
                if let FromPlugin::Strip { strip } = message {
                    if is(&strip, &payload) {
                        return strip;
                    }
                }
            }
            assert!(Instant::now() < by, "no such strip");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn what_plays_is_shown_without_a_window_over_one_connection() {
        let (folder, core) = (Folder::new(), Core::new());
        let kept = Kept {
            output: Some("o1".into()),
            ..kept(&core, Keys::default())
        };
        Store::new(folder.0.clone()).write(&kept);
        let mut roon = Engine::new(folder.0.clone(), Times::default());
        let (done, is_done) = channel();
        let server = std::thread::spawn(move || {
            let (mut guest, asked) = core.listener(zones());
            let mut pressed = Vec::new();
            while let Some(request) = guest.next() {
                match request.name.rsplit('/').next().unwrap() {
                    "get_image" => guest.picture(&request, b"a cover"),
                    "control" => {
                        guest.complete(&request, "Success", None);
                        pressed.push(request.json()["control"].clone());
                        let paused = json!({"zones_changed": [zone(1, "paused", "A", 30)]});
                        guest.go_on(&asked, "Changed", paused);
                    }
                    _ => {}
                }
            }
            done.send(()).unwrap();
            pressed
        });
        roon.stay(Host::default().remote());
        let shown = strip(|s, cover| s.is_some() && cover == b"a cover").unwrap();
        let offers = |strip: &Strip, button: &str| {
            let button = button.into();
            strip.offers(&Act::Pressed { button })
        };
        assert!(shown.layout.is_some() && offers(&shown, "pause"));
        let press = |button: &str| Act::Pressed {
            button: button.into(),
        };
        roon.strip(&press("pause"));
        strip(|s, _| s.as_ref().is_some_and(|s| offers(s, "play")));
        // A window comes and goes, and it is the same connection all along.
        let running = open(&mut roon, Some(kept));
        until_shown(&running);
        roon.window_closed();
        roon.strip(&press("play"));
        std::thread::sleep(Duration::from_millis(100));
        assert!(is_done.try_recv().is_err());
        close(&mut roon);
        assert_eq!(server.join().unwrap(), ["pause", "play"]);
        strip(|s, _| s.is_none());
    }

    #[test]
    fn without_leave_from_a_server_nothing_is_connected_for_the_strip() {
        let (folder, core) = (Folder::new(), Core::new());
        let unknown = Kept {
            tokens: Default::default(),
            ..kept(&core, keys())
        };
        Store::new(folder.0.clone()).write(&unknown);
        let mut roon = Engine::new(folder.0.clone(), Times::default());
        roon.stay(Host::default().remote());
        assert!(roon.open.is_none());
        // Nor does it stay for one that has not let this in when the window goes.
        open(&mut roon, None);
        roon.window_closed();
        assert!(roon.open.is_none());
    }

    #[test]
    fn a_press_that_waits_when_the_window_opens_is_done_by_the_player() {
        let (folder, core) = (Folder::new(), Core::new());
        let kept = Kept {
            output: Some("o2".into()),
            ..kept(&core, keys())
        };
        Store::new(folder.0.clone()).write(&kept);
        let mut roon = Engine::new(folder.0.clone(), Times::default());
        say(&roon, Press::Previous);
        // The server says nothing more for now.
        let (mut away, _) = core.guest();
        let (again, (all, is_all)) = (roon.away.clone(), channel());
        let server = std::thread::spawn(move || {
            assert_eq!(away.next(), None);
            let (mut guest, register) = core.guest();
            // Another press comes after it, whether or not the player has its zones by then.
            let press = Say::Press(Press::Play, Instant::now());
            again.send(press).unwrap();
            guest.registered(&register);
            let asked = guest.asked("com.roonlabs.transport:2/subscribe_zones");
            guest.go_on(&asked, "Subscribed", json!({"zones": zones()}));
            guest.asked("com.roonlabs.transport:2/subscribe_queue");
            let done = [controlled(&mut guest), controlled(&mut guest)];
            all.send(()).unwrap();
            assert_eq!(guest.next(), None);
            done
        });
        open(&mut roon, None);
        is_all.recv_timeout(Duration::from_secs(20)).unwrap();
        close(&mut roon);
        let done = ["previous", "playpause"].map(|what| ("z2".into(), what.into()));
        assert_eq!(server.join().unwrap(), done);
    }

    #[test]
    fn a_window_shows_what_was_chosen_in_the_one_just_before() {
        let (folder, core) = (Folder::new(), Core::new());
        let kept = Kept {
            output: Some("o1".into()),
            ..kept(&core, keys())
        };
        Store::new(folder.0.clone()).write(&kept);
        let mut roon = Engine::new(folder.0.clone(), Times::default());
        let server = std::thread::spawn(move || {
            let (mut guest, _) = core.listener(zones());
            while guest.next().is_some() {}
            let (mut guest, _) = core.listener(zones());
            let queue = guest.asked("com.roonlabs.transport:2/subscribe_queue");
            queue.json()["zone_or_output_id"].clone()
        });
        let running = open(&mut roon, None);
        until_shown(&running);
        // Chosen once more it is the same.
        let again = open(&mut roon, None);
        assert!(Arc::ptr_eq(&running.player, &again.player));
        for output in ["o1", "o2"].into_iter().cycle().take(20) {
            let order = Order::Keep(output.into());
            running.orders.send(Input::Order(order)).unwrap();
        }
        roon.close();
        open(&mut roon, None);
        assert_eq!(server.join().unwrap(), "z2");
    }

    #[test]
    fn a_hotkey_while_the_window_goes_waits_for_its_connection_to_end() {
        let (folder, core) = (Folder::new(), Core::new());
        Store::new(folder.0.clone()).write(&kept(&core, keys()));
        let roon = Engine::new(folder.0.clone(), Times::default());
        let (tx, _orders) = channel();
        let mut player = Player::new(tx, Arc::new(|| ()));
        player.close();
        let player = Arc::new(Mutex::new(player));
        let (free, freed) = channel();
        let opened = Say::Opened(player, Host::default().remote(), free);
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
        let mut roon = Engine::new(folder.0.clone(), times);
        // One window, so that there is a way to say something.
        let server = std::thread::spawn(move || {
            let (mut guest, _) = core.listener(zones());
            while guest.next().is_some() {}
            // It never answers the registration.
            let (mut guest, _) = core.guest();
            assert_eq!(guest.next(), None);
            let (mut guest, _) = core.listener(zones());
            guest.asked("com.roonlabs.transport:2/control").json()["control"].clone()
        });
        let running = open(&mut roon, None);
        until_shown(&running);
        close(&mut roon);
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
