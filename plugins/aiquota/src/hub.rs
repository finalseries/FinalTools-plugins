//! What is known, when it is asked for again, and what the person does about it.

use std::collections::BTreeMap;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::{Level, PictureId, MAX_GAUGES, MAX_NOTICE, MAX_RINGS};
use ft_plugin_guest::core::settings::{self as sheet, Value};
use ft_plugin_guest::core::ui::{Event, MAX_SMALL_DIALS};
use ft_plugin_guest::Remote;
use lang::{tr, trf, Text};
use shown_pictures::Pictures;

use crate::ask::{Ask, Outcome, Said};
use crate::draw::{self, LOOKS};
use crate::google::{Page, Show};
use crate::kept::{Kept, Pending, Remind, Store, DAYS};
use crate::net;
use crate::service::{Account, Card, Failure, Reading, Service, ALL};
use crate::settings;
use crate::urge;

/// Seconds after which what a program said is asked for again when the person looks.
const FRESH: u64 = 5 * 60;
/// And when it could not say, or what it said is over.
const AGAIN: u64 = 60;
/// Seconds after which the address of a program that has to be asked for it apart is asked for again. Only the person's own
/// program may be signed in with another account meanwhile.
const ADDRESS: u64 = 12 * 60 * 60;
/// How often, and after how long each, the limits are read again for a used card to show.
const READS: usize = 3;
/// Accounts that can be added: each takes a line of the panel, which has room for so much.
pub const MOST: usize = 20;
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 2_000 });
/// Gauges, and rings around one, that every FinalTools takes. One from before it took more ends a plug-in that sends them.
const GAUGES: usize = 5;
const RINGS: usize = 2;
/// A thread's page of the settings comes so long after the one that answered FinalTools at the earliest. That one is on its way
/// without the lock, and would else come last and stand there.
const AFTER: Duration = Duration::from_millis(50);
/// Characters of a key: more than any has.
const LONGEST_KEY: usize = 512;
const BUSY: Text = Text::new(
    "正在登录另一个账号，请先完成或取消",
    "Another account is being signed in. Finish or cancel that first",
);
const NOT_NOW: Text = Text::new(
    "设置保存不了，暂时不能添加账号",
    "Couldn’t save settings, so accounts can’t be added right now",
);
const NOT_ADDED: Text = Text::new(
    "设置保存不了，没有添加这个账号",
    "Couldn’t save settings. The account wasn’t added",
);
const CANCELED: Text = Text::new("已取消登录", "Sign-in canceled");
const AFTER_ALL: Text = Text::new(
    "取消前已完成登录，额度已更新",
    "Sign-in finished before it was canceled. Usage is up to date",
);
const IN_USE: Text = Text::new(
    "正在查询这个账号，请稍后再移除",
    "This account is being checked. Try removing it again later",
);
const NOT_REMOVED: Text = Text::new(
    "设置保存不了，没有移除",
    "Couldn’t save settings. The account wasn’t removed",
);
const FILES_LEFT: Text = Text::new(
    "已移除，但有登录文件暂时删不掉，之后会再试",
    "Removed, but some sign-in files couldn’t be deleted yet. They’ll be deleted later",
);
/// Where the person finds OpenCode's.
const KEYS: &str = "https://opencode.ai/auth";
/// Where Claude's cards are used.
const CLAUDE: &str = "https://claude.ai/settings/usage";

/// How it stands with an account, as long as the process runs.
#[derive(Clone, Debug, Default)]
pub struct Now {
    /// It is being asked.
    pub busy: bool,
    pub missing: bool,
    /// When it was asked last, in Unix seconds.
    pub tried: Option<u64>,
    /// What came of that, if not a reading.
    pub failure: Option<Failure>,
}

/// What the panel is about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Dials,
    /// `more`: which service to add an account of. Where the settings have a page, only how a sign-in goes on and where that is.
    Edit { more: bool },
    /// Typing the key of an account, or of one to add. `away`: the person was sent to the page that has it, which closes the
    /// panel, and will be back.
    Key {
        account: Option<Account>,
        away: bool,
    },
    /// Using a reset card, and what came of it.
    Card(Using),
    /// When a card that is over soon asks to be seen, and how.
    Remind,
}

/// The use of a card that the panel is about: this account's, and this card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Using {
    pub account: Account,
    pub pending: Pending,
    /// It was asked for before. Nobody knows what came of it, or it goes on.
    pub asked: bool,
    pub outcome: Option<Outcome>,
}

/// A sign-in that goes on.
pub struct Signing {
    pub account: Account,
    /// The window of the page the person signs in with, which is the panel as long as there is one.
    pub page: Option<Page>,
    /// That was there, and what comes of it is being looked at.
    pub passed: bool,
    stop: Arc<AtomicBool>,
}

impl Signing {
    /// Whether it was given up and only has to end yet.
    pub fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// What came of adding an account, signing in to one or removing it. It is put into words as it is drawn: the language may
/// be another one by then.
#[derive(Clone, Debug)]
pub enum Note {
    Is(Text),
    Added(String),
    Again(String),
    /// With a service that does not say whose the account is.
    AgainWith(Service),
    /// It is another account's address.
    Twice(String),
    Not(Service),
    Failed(Service, Failure),
}

impl Note {
    pub fn words(&self) -> String {
        match self {
            Note::Is(text) => (*text).into(),
            Note::Added(whose) => trf!("已添加 {whose}", "Added {whose}"),
            Note::Again(mail) => trf!("已重新登录 {mail}", "Signed in again as {mail}"),
            Note::AgainWith(service) => {
                let name = service.name();
                trf!("已重新登录 {name}", "Signed in to {name} again")
            }
            Note::Twice(mail) => trf!(
                "{mail} 已经在列表里了，请换一个账号登录",
                "{mail} is already in the list. Sign in with a different account"
            ),
            Note::Not(service) => {
                let name = service.name();
                trf!("{name} 没有登录成功", "Couldn’t sign in to {name}")
            }
            Note::Failed(service, failure) => failure.words(*service),
        }
    }
}

/// What came of a sign-in, for the settings.
#[derive(Clone, Debug)]
pub struct Signed {
    pub service: Service,
    pub note: Note,
    /// It is not an account more, though nobody gave it up.
    pub failed: bool,
}

#[derive(Default)]
pub struct State {
    pub kept: Kept,
    /// There is something kept that cannot be read. It is left as it is, so nothing new is kept.
    pub unread: bool,
    now: BTreeMap<Account, Now>,
    pub view: View,
    pub signing: Option<Signing>,
    /// Whose card is being used: one at a time.
    pub spending: Option<Account>,
    /// The account whose removal was asked for once.
    pub removing: Option<Account>,
    /// The account whose small card was pressed: it has a large one until the panel closes.
    pub picked: Option<Account>,
    /// What came of the last sign-in.
    pub note: Option<Note>,
    /// The same, where the person looks at the settings and did nothing since.
    pub signed: Option<Signed>,
    /// This FinalTools has a page for the settings, so the panel has none.
    pub settings: bool,
    /// The person looks at that page.
    looks: bool,
    /// The page as FinalTools has it, and when it was last handed over as an answer.
    told: Option<sheet::Page>,
    answered: Option<Instant>,
    /// This FinalTools shows one ring for each service with the others over it, and small cards.
    stacks: bool,
    /// Its panel has a place for a window of the plug-in's own.
    hosted: bool,
    /// It takes [`MAX_GAUGES`] and [`MAX_RINGS`].
    six: bool,
    /// The key as far as it is typed.
    typed: String,
    pictures: Pictures,
    open: bool,
}

impl State {
    /// All of them, in the order of their rings.
    pub fn accounts(&self) -> Vec<Account> {
        let programs = ALL.into_iter().filter(|s| !s.asked_here());
        let first = programs.map(Account::first);
        let mut all: Vec<_> = first.chain(self.kept.added.iter().copied()).collect();
        all.sort();
        all
    }

    fn account(&self, id: &str) -> Option<Account> {
        self.accounts().into_iter().find(|a| a.to_string() == id)
    }

    /// Gives the sign-in up that goes on.
    fn stop(&self) {
        if let Some(signing) = &self.signing {
            signing.stop.store(true, Ordering::Relaxed);
        }
    }

    /// How many of them can be on.
    pub fn room(&self) -> usize {
        if self.stacks {
            MAX_SMALL_DIALS
        } else {
            GAUGES
        }
    }

    /// Whether an account with `service` can be added here.
    pub fn takes_more(&self, service: Service) -> bool {
        service.takes_more()
            && !self.now(Account::first(service)).missing
            && (self.hosted || service != Service::Gemini)
    }

    /// How many rings fit around one logo.
    pub fn rings(&self) -> usize {
        if self.six {
            MAX_RINGS
        } else {
            RINGS
        }
    }

    /// Whether what is typed may be a key.
    pub fn has_key(&self) -> bool {
        may_be_key(self.typed.trim())
    }

    pub fn now(&self, account: Account) -> Now {
        self.now.get(&account).cloned().unwrap_or_default()
    }

    /// Those that are on: they have rings and are asked about.
    pub fn shown(&self) -> Vec<Account> {
        let on = |a: &Account| !self.kept.off.contains(a) && !self.now(*a).missing;
        self.accounts().into_iter().filter(on).collect()
    }

    /// What was kept could be read after all, or is begun anew.
    fn begin(&mut self, kept: Kept) {
        (self.kept, self.unread) = (kept, false);
        // Not everything that was said is in it.
        self.now.values_mut().for_each(|of| of.tried = None);
        // A use that was asked for before may be: the person is to be told that first.
        if matches!(self.view, View::Card(_)) {
            self.view = View::Dials;
        }
    }

    /// Turns off what there is no room for: first what was not among `before`, which the person sees, then what was not
    /// heard of for the longest time.
    fn fit(&mut self, before: &[Account]) -> bool {
        let mut on = self.shown();
        let over = on.len().saturating_sub(self.room());
        let heard = |a: &Account| self.kept.said.get(a).map(|r| r.at);
        on.sort_by_key(|a| (before.contains(a), heard(a), std::cmp::Reverse(*a)));
        self.kept.off.extend(on.into_iter().take(over));
        over > 0
    }
}

fn may_be_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= LONGEST_KEY && net::plain(key)
}

/// Lets so many programs run at a time: each is a whole one, and there may be many accounts.
#[derive(Default)]
struct Gate {
    running: Mutex<usize>,
    ended: Condvar,
}

impl Gate {
    const MOST: usize = 5;

    fn through<T>(&self, run: impl FnOnce() -> T) -> T {
        let running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        let full = |running: &mut usize| *running >= Self::MOST;
        let running = self.ended.wait_while(running, full);
        *running.unwrap_or_else(PoisonError::into_inner) += 1;
        let of = run();
        *self.running.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        self.ended.notify_one();
        of
    }
}

pub struct Hub {
    gate: Gate,
    store: Store,
    world: Box<dyn Ask>,
    remote: Remote,
    state: Mutex<State>,
}

impl Hub {
    /// Shows what was kept. No program is asked before the person looks.
    pub fn new(store: Store, world: Box<dyn Ask>, remote: Remote) -> Arc<Hub> {
        let (stacks, settings) = (remote.takes_stacks(), remote.takes_settings());
        Hub::begin(store, world, remote, stacks, settings)
    }

    fn begin(
        store: Store,
        world: Box<dyn Ask>,
        remote: Remote,
        stacks: bool,
        settings: bool,
    ) -> Arc<Hub> {
        let kept = store.read();
        let state = State {
            unread: kept.is_none(),
            kept: kept.unwrap_or_default(),
            stacks,
            settings,
            hosted: remote.is_hosted(),
            six: stacks && remote.takes_six(),
            ..State::default()
        };
        let hub = Hub {
            gate: Gate::default(),
            store,
            world,
            remote,
            state: Mutex::new(state),
        };
        {
            let mut state = hub.state();
            hub.sweep(&mut state);
            hub.find(&mut state);
            hub.show(&mut state);
        }
        Arc::new(hub)
    }

    /// Whether it is on the disk now.
    fn save(&self, state: &State) -> bool {
        !state.unread && self.store.write(&state.kept)
    }

    /// Takes the folders away that are to go. What cannot be is tried again the next time.
    fn sweep(&self, state: &mut State) {
        let signing = state.signing.as_ref().map(|s| s.account);
        let State { kept, unread, .. } = state;
        let before = kept.unwanted.len();
        if *unread {
            return;
        }
        let added = &kept.added;
        kept.unwanted.retain(|account| {
            let theirs = signing == Some(*account);
            theirs || !(added.contains(account) || self.store.forget(*account))
        });
        if kept.unwanted.len() != before {
            self.save(state);
        }
    }

    /// What is run to ask a service. Nothing is where the plug-in asks it.
    fn program(&self, service: Service) -> Option<PathBuf> {
        if service.asked_here() {
            Some(PathBuf::new())
        } else {
            self.world.find(service)
        }
    }

    /// The programs that are there now, in the order of [`ALL`].
    fn find(&self, state: &mut State) -> [Option<PathBuf>; ALL.len()] {
        let programs = ALL.map(|service| self.program(service));
        let before = state.shown();
        for account in state.accounts() {
            let of = state.now.entry(account).or_default();
            of.missing = programs[account.service as usize].is_none();
            match of.failure {
                _ if of.missing => of.failure = Some(Failure::Missing),
                Some(Failure::Missing) => of.failure = None,
                _ => {}
            }
        }
        if state.fit(&before) {
            self.save(state);
        }
        programs
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn draw(&self) {
        self.show(&mut self.state());
    }

    /// The texts are in another language from here on.
    pub fn language(&self) {
        let mut state = self.state();
        if let Some(page) = state.signing.as_ref().and_then(|s| s.page) {
            page.language();
        }
        self.show(&mut state);
    }

    /// Under the lock, so that what is sent last is what is known last.
    fn show(&self, state: &mut State) {
        self.paint(state);
        if !state.looks {
            return;
        }
        let page = self.page_of(state);
        if state.told.as_ref() != Some(&page) {
            let since = state.answered.map_or(AFTER, |at| at.elapsed());
            std::thread::sleep(AFTER.saturating_sub(since));
            state.told = Some(page.clone());
            self.remote.settings(page);
        }
    }

    /// The rings and the panel.
    fn paint(&self, state: &mut State) {
        let now = self.world.now();
        let clock = |unix| self.world.local(unix);
        let dark = self.remote.dark();
        let shown = state.shown();
        let badges = draw::badges(state, &shown);
        let gauges: Vec<_> = if state.stacks {
            let stack = |(front, others): (Account, Vec<Account>)| {
                let gauge = draw::stack(state, front, &others, &badges, now, &clock);
                (front.service.logo(dark), gauge)
            };
            let stacks = urge::stacks(state, &shown, now);
            let most = if state.six { MAX_GAUGES } else { GAUGES };
            stacks.into_iter().take(most).map(stack).collect()
        } else {
            let gauge = |a: Account| {
                let gauge = draw::gauge(state, a, &badges, now, &clock);
                (a.service.logo(dark), gauge)
            };
            shown.into_iter().map(gauge).collect()
        };
        self.remote.gauges(&gauges);
        if state.open {
            let tree = draw::panel(state, now, dark, &clock);
            state.pictures.show(&self.remote, tree);
        }
    }

    /// The logos of the panel, for a panel that opens and another theme.
    fn pictures(&self) -> Pictures {
        let mut pictures = Pictures::default();
        let dark = self.remote.dark();
        for service in ALL {
            let picture = PictureId(draw::logo(service, dark));
            pictures.put(&self.remote, picture, service.logo(dark));
        }
        pictures
    }

    pub fn theme(&self) {
        let mut state = self.state();
        if state.open {
            state.pictures = self.pictures();
        }
        self.show(&mut state);
    }

    /// The person looks: what is old, or `all`, is asked for.
    pub fn look(self: &Arc<Self>, all: bool) {
        let mut state = self.state();
        self.ask(&mut state, all);
        self.show(&mut state);
    }

    /// What there is on this computer, which asks no service.
    fn look_here(&self, state: &mut State) -> [Option<PathBuf>; ALL.len()] {
        if state.unread {
            // Another program may have had it open.
            if let Some(kept) = self.store.read() {
                state.begin(kept);
            }
        }
        self.sweep(state);
        self.find(state)
    }

    fn ask(self: &Arc<Self>, state: &mut State, all: bool) {
        let programs = self.look_here(state);
        let now = self.world.now();
        for account in state.shown() {
            let of = state.now.entry(account).or_default();
            let program = programs[account.service as usize].clone();
            let Some(program) = program.filter(|_| !of.busy && state.spending != Some(account))
            else {
                continue;
            };
            let reading = state.kept.said.get(&account);
            let last = of.tried.max(reading.map(|r| r.at));
            let good = if reading.is_some_and(|r| r.holds(now)) && of.failure.is_none() {
                FRESH
            } else {
                AGAIN
            };
            // A clock that was set back tells nothing.
            let due = last.is_none_or(|last| now < last || now - last >= good);
            if !due && !all {
                continue;
            }
            let known = reading.is_some_and(|r| {
                r.mail.is_some() && (account.added() || now.saturating_sub(r.mail_at) < ADDRESS)
            });
            (of.busy, of.tried) = (true, Some(now));
            let hub = self.clone();
            std::thread::spawn(move || {
                let ask = || hub.world.ask(account, &program, all || !known);
                let said = hub.gate.through(ask);
                hub.said(account, said);
            });
        }
    }

    fn said(&self, account: Account, said: Result<Said, Failure>) {
        let mut state = self.state();
        self.keep(&mut state, account, said);
        self.show(&mut state);
    }

    fn keep(&self, state: &mut State, account: Account, said: Result<Said, Failure>) {
        // It was taken away meanwhile.
        if !state.accounts().contains(&account) {
            return;
        }
        let at = self.world.now();
        let State {
            kept, now, view, ..
        } = state;
        let of = now.entry(account).or_default();
        (of.busy, of.failure) = (false, said.as_ref().err().copied());
        match said {
            Ok(Said {
                limits,
                mail,
                cards,
                listed,
            }) => {
                // A card that is not there any more can be asked about no more. Only who it is now tells whose these are.
                kept.pending.retain(|p| {
                    let theirs = p.service == account.service && Some(&p.mail) == mail.as_ref();
                    let gone = match &p.card {
                        Some(_) => cards.iter().all(|c| c.id != p.card),
                        None => cards.is_empty(),
                    };
                    !(theirs && listed && gone || p.expires.is_some_and(|e| e <= at))
                });
                let mail = match mail {
                    Some(mail) => (Some(mail), at),
                    // Only Antigravity can skip looking up the address.
                    None if account.service == Service::Antigravity => kept
                        .said
                        .remove(&account)
                        .map_or((None, 0), |old| (old.mail, old.mail_at)),
                    None => (None, 0),
                };
                if let View::Card(using) = view {
                    let unsure = using.outcome == Some(Outcome::Unsure);
                    let asks = using.asked && using.outcome.is_none();
                    let goes_on = state.spending == Some(using.account);
                    if !goes_on
                        && using.account == account
                        && (unsure || using.outcome.is_none())
                        && mail
                            .0
                            .as_ref()
                            .is_some_and(|owner| owner != &using.pending.mail)
                    {
                        using.outcome = Some(Outcome::Elsewhere);
                    } else if (unsure || asks) && !goes_on && !kept.pending.contains(&using.pending)
                    {
                        using.outcome = Some(Outcome::Gone);
                    }
                }
                let reading = Reading {
                    at,
                    limits,
                    mail: mail.0,
                    mail_at: mail.1,
                    cards,
                };
                kept.said.insert(account, reading);
                self.save(state);
            }
            // What was known is somebody's who is not signed in any more.
            Err(Failure::SignedOut) => {
                if kept.said.remove(&account).is_some() {
                    self.save(state);
                }
            }
            // The rest passes, and what was known is shown with its time meanwhile.
            Err(_) => {}
        }
    }

    pub fn open(self: &Arc<Self>) {
        {
            let mut state = self.state();
            state.open = true;
            state.removing = None;
            if let View::Key { away, .. } = &mut state.view {
                *away = false;
            }
            state.pictures = self.pictures();
        }
        self.look(false);
    }

    /// The next panel begins with the dials, unless something goes on: then what comes of it is there to be read.
    pub fn close(&self) {
        let mut state = self.state();
        state.open = false;
        state.picked = None;
        let away = matches!(state.view, View::Key { away: true, .. });
        if state.spending.is_none() && state.signing.is_none() && !away {
            state.view = View::Dials;
        }
        state.typed.clear();
    }

    /// The person looks at the settings. No service is asked for that.
    pub fn settings_open(&self) {
        let mut state = self.state();
        (state.looks, state.signed) = (true, None);
        self.look_here(&mut state);
        self.paint(&mut state);
    }

    pub fn settings_closed(&self) {
        let mut state = self.state();
        (state.looks, state.told) = (false, None);
    }

    /// The page FinalTools asks for.
    pub fn settings(&self) -> sheet::Page {
        let mut state = self.state();
        let page = self.page_of(&state);
        (state.told, state.answered) = (Some(page.clone()), Some(Instant::now()));
        page
    }

    fn page_of(&self, state: &State) -> sheet::Page {
        let clock = |unix| self.world.local(unix);
        settings::page(state, self.world.now(), self.remote.dark(), &clock)
    }

    /// The person set a row of the settings. Why it did not come about, if it did not.
    pub fn set(self: &Arc<Self>, id: &str, value: &Value) -> Result<(), String> {
        let mut state = self.state();
        state.signed = None;
        let done = self.put(&mut state, id, value);
        self.paint(&mut state);
        done
    }

    fn put(self: &Arc<Self>, state: &mut State, id: &str, value: &Value) -> Result<(), String> {
        if state.unread {
            if id == "restart" {
                let kept = self.store.restart(self.world.now());
                let kept = kept.ok_or(tr!(
                    "设置文件正被别的程序使用，请稍后再试",
                    "The settings file is in use by another app. Try again later"
                ))?;
                state.begin(kept);
            }
            return Ok(());
        }
        let remind = state.kept.remind;
        match (id, value) {
            ("remind", Value::On(on)) => return self.remind(state, remind.turned(*on)),
            ("days", Value::Chosen(days)) => {
                let days = DAYS.into_iter().find(|d| d.to_string() == *days);
                return self.remind(state, remind.at(days.unwrap_or(remind.days)));
            }
            ("look", Value::Chosen(look)) => {
                let look = LOOKS.into_iter().find(|l| l.1 == look);
                let look = look.map_or(remind.look, |l| l.0);
                return self.remind(state, Remind { look, ..remind });
            }
            ("keys", Value::Pressed) => {
                self.world.browse(KEYS);
                return Ok(());
            }
            ("stop", Value::Pressed) => {
                state.stop();
                return Ok(());
            }
            _ => {}
        }
        // What the panel is about is not this.
        let view = state.view.clone();
        if let ("key", Value::Text(key)) = (id, value) {
            let key = key.trim();
            if !may_be_key(key) {
                return Err(tr!(
                    "这不像 API 密钥，请回到 opencode.ai 再复制一次",
                    "That doesn’t look like an API key. Copy it again at opencode.ai"
                )
                .into());
            }
            let added = self.add(state, Service::OpenCode, Some(key.into()));
            state.view = view;
            return added;
        }
        let (what, of) = id.split_once('.').unwrap_or(("show", id));
        if what == "new" {
            let service = ALL.into_iter().find(|s| s.command() == of);
            // The others need more than a press.
            let service = service.filter(|s| state.takes_more(*s) && settings::by_press(*s));
            let added = service.map_or(Ok(()), |s| self.add(state, s, None));
            state.view = view;
            return added;
        }
        // One that is gone has no row on the page that follows.
        let Some(account) = state.account(of) else {
            return Ok(());
        };
        match (what, value) {
            ("show", Value::On(on)) => {
                self.switch(state, account, *on)?;
                if state.open {
                    self.ask(state, false);
                }
            }
            ("remove", Value::Pressed) if account.added() => {
                // Its row is gone, and maybe the page it was on.
                if let Some(note) = self.remove(state, account)? {
                    self.remote.notify(note.s(), Level::Info);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The settings opened the panel with what is to be done in it.
    pub fn input(self: &Arc<Self>, text: &str) {
        let mut state = self.state();
        // The language may be another one than when the page was sent.
        let gemini = settings::GEMINI.both().contains(&text);
        if state.settings && gemini && state.takes_more(Service::Gemini) {
            // One that goes on shows itself.
            let _ = self.add(&mut state, Service::Gemini, None);
            self.show(&mut state);
        }
    }

    /// Puts an account's ring in the input row or takes it out. Why not, if it is not so now.
    fn switch(&self, state: &mut State, account: Account, on: bool) -> Result<(), String> {
        let before = state.kept.off.clone();
        if !on {
            state.kept.off.insert(account);
        } else if state.kept.off.contains(&account) {
            if state.shown().len() >= state.room() {
                return Err(trf!(
                    "最多同时显示 {} 个，请先关掉一个",
                    "Up to {} can be shown at once. Turn one off first",
                    state.room()
                ));
            }
            state.kept.off.remove(&account);
        }
        if state.kept.off != before && !self.save(state) {
            state.kept.off = before;
            return Err(tr!(
                "设置保存不了，显示的账号没有改变",
                "Couldn’t save settings. The accounts shown didn’t change"
            )
            .into());
        }
        Ok(())
    }

    fn remind(&self, state: &mut State, remind: Remind) -> Result<(), String> {
        let before = std::mem::replace(&mut state.kept.remind, remind);
        if remind != before && !self.save(state) {
            state.kept.remind = before;
            return Err(tr!(
                "设置保存不了，提醒没有改变",
                "Couldn’t save settings. The reminder didn’t change"
            )
            .into());
        }
        Ok(())
    }

    pub fn event(self: &Arc<Self>, event: &Event) {
        let mut state = self.state();
        let removing = state.removing.take();
        match event {
            Event::Clicked { id } => match id.as_str() {
                "again" => self.ask(&mut state, true),
                "restart" if state.unread => {
                    if let Some(kept) = self.store.restart(self.world.now()) {
                        state.begin(kept);
                        self.ask(&mut state, false);
                    }
                }
                "edit" => {
                    state.view = View::Edit { more: false };
                    state.note = None;
                }
                "add" => state.view = View::Edit { more: true },
                "less" => {
                    state.typed.clear();
                    state.view = if state.settings {
                        View::Dials
                    } else {
                        View::Edit { more: false }
                    };
                }
                "keys" => {
                    if let View::Key { away, .. } = &mut state.view {
                        *away = true;
                    }
                    self.world.browse(KEYS);
                }
                "enter" => self.enter(&mut state),
                "remind" => state.view = View::Remind,
                "done" => state.view = View::Dials,
                "stop" => state.stop(),
                id => {
                    let (what, id) = id.split_once('.').unwrap_or_default();
                    match what {
                        "new" => {
                            let service = ALL.into_iter().find(|s| s.command() == id);
                            if let Some(service) = service.filter(|s| state.takes_more(*s)) {
                                if service.by_key() {
                                    state.view = View::Key {
                                        account: None,
                                        away: false,
                                    };
                                } else {
                                    let _ = self.add(&mut state, service, None);
                                }
                            }
                        }
                        "remove" => match state.account(id).filter(|a| a.added()) {
                            Some(account) if removing == Some(account) => {
                                let removed = self.remove(&mut state, account);
                                state.note = removed.unwrap_or_else(Some).map(Note::Is);
                            }
                            account => state.removing = account,
                        },
                        _ => {}
                    }
                }
            },
            // Over the page to sign in with. In the page itself it is heard there.
            Event::Key { key, .. } if key == "escape" => {
                if let Some(signing) = state.signing.as_ref().filter(|s| s.page.is_some()) {
                    signing.stop.store(true, Ordering::Relaxed);
                }
            }
            Event::Changed { id, value } if id == "key" => state.typed = value.clone(),
            Event::Submitted { id, value } if id == "key" => {
                state.typed = value.clone();
                self.enter(&mut state);
            }
            // The keyboard is with the input box until the field is pressed, so a key may end up there.
            Event::Entered { text } if matches!(state.view, View::Key { .. }) => {
                state.typed = text.clone();
                self.enter(&mut state);
            }
            Event::Switched { id, on } => {
                let Some(account) = state.account(id) else {
                    return;
                };
                if let Err(why) = self.switch(&mut state, account, *on) {
                    self.remote.notify(&why, Level::Warning);
                }
                self.ask(&mut state, false);
            }
            Event::Chosen { id, option } => {
                let mut remind = state.kept.remind;
                match id.as_str() {
                    "days" => {
                        let days = DAYS.into_iter().find(|d| d.to_string() == *option);
                        remind = remind.at(days.unwrap_or(remind.days));
                    }
                    "look" => {
                        let look = LOOKS.into_iter().find(|l| l.1 == option.as_str());
                        remind.look = look.map_or(remind.look, |l| l.0);
                    }
                    _ => {}
                }
                if let Err(why) = self.remind(&mut state, remind) {
                    self.remote.notify(&why, Level::Warning);
                }
            }
            Event::RowClicked { row, .. } => state.picked = state.account(row).or(state.picked),
            Event::RowButton { row, button, .. } => {
                let Some(account) = state.account(row) else {
                    return;
                };
                match button.as_str() {
                    "card" if account.service == Service::Claude => self.world.browse(CLAUDE),
                    "card" => self.offer(&mut state, account),
                    "use" => self.redeem(&mut state, account),
                    "sign" if account.service.by_key() => {
                        state.view = View::Key {
                            account: Some(account),
                            away: false,
                        };
                    }
                    "sign" => {
                        let _ = self.sign_in(&mut state, account, None);
                    }
                    // Not while it is being used: what came of it is to be read.
                    "back" if state.spending.is_none() => state.view = View::Dials,
                    _ => {}
                }
            }
            _ => {}
        }
        self.show(&mut state);
    }

    /// Asks the person about the card that is over first, or once more about one that nobody knows the end of.
    fn offer(&self, state: &mut State, account: Account) {
        let now = self.world.now();
        let Some(reading) = state.kept.said.get(&account) else {
            return;
        };
        let Some(mail) = &reading.mail else { return };
        let service = account.service;
        let mut before = state.kept.pending.iter();
        let before = before.find(|p| p.service == service && p.mail == *mail);
        let pending = match (before, reading.cards(now).first()) {
            (Some(before), _) => before.clone(),
            (None, Some(card)) => Pending {
                key: key(),
                service,
                mail: mail.clone(),
                card: card.id.clone(),
                expires: card.expires,
            },
            (None, None) => return,
        };
        state.view = View::Card(Using {
            account,
            asked: state.kept.pending.contains(&pending),
            pending,
            outcome: None,
        });
    }

    /// Uses the card the person was asked about, and no other. Only what was pressed on the panel that asked comes here.
    fn redeem(self: &Arc<Self>, state: &mut State, account: Account) {
        let View::Card(using) = &state.view else {
            return;
        };
        let open = matches!(using.outcome, None | Some(Outcome::Unsure));
        if using.account != account || !open || state.spending.is_some() || state.now(account).busy
        {
            return;
        }
        let (pending, asked) = (using.pending.clone(), using.asked);
        let program = self.program(account.service);
        let program = match self.ready(state, account, &pending, asked) {
            Ok(()) => program.ok_or(Outcome::Unsent),
            Err(outcome) => Err(outcome),
        };
        // Without its key kept, it could be used twice.
        let program = program.and_then(|program| {
            if !asked {
                state.kept.pending.push(pending.clone());
                if !self.save(state) {
                    state.kept.pending.pop();
                    return Err(Outcome::Unsent);
                }
            }
            Ok(program)
        });
        let View::Card(using) = &mut state.view else {
            return;
        };
        let program = match program {
            Ok(program) => program,
            Err(outcome) => {
                using.outcome = Some(outcome);
                return;
            }
        };
        (using.asked, using.outcome) = (true, None);
        state.spending = Some(account);
        let hub = self.clone();
        std::thread::spawn(move || {
            let outcome = hub.world.redeem(account, &program, &pending);
            hub.redeemed(account, &program, &pending, !asked, outcome);
        });
    }

    /// Whether it is still as the person was told.
    fn ready(
        &self,
        state: &State,
        account: Account,
        pending: &Pending,
        asked: bool,
    ) -> Result<(), Outcome> {
        let reading = state.kept.said.get(&account).ok_or(Outcome::Unsent)?;
        if reading.mail.as_ref() != Some(&pending.mail) {
            return Err(Outcome::Elsewhere);
        }
        let there = if asked {
            state.kept.pending.contains(pending)
        } else {
            let cards = reading.cards(self.world.now());
            let same = |c: &&Card| c.id == pending.card && c.expires == pending.expires;
            cards.iter().any(same)
        };
        there.then_some(()).ok_or(Outcome::Gone)
    }

    /// `first`: it was asked for the first time.
    fn redeemed(
        &self,
        account: Account,
        program: &Path,
        pending: &Pending,
        first: bool,
        outcome: Outcome,
    ) {
        let reset = matches!(outcome, Outcome::Reset | Outcome::Already);
        let before = {
            let mut state = self.state();
            // Once confirmed, the previous numbers are wrong even if the next lookup fails.
            let before = if reset {
                state.kept.said.remove(&account)
            } else {
                None
            };
            let over = match outcome {
                Outcome::Unsure => false,
                // This time nothing was asked. The time before it may have been.
                Outcome::Unsent | Outcome::Elsewhere | Outcome::Gone => first,
                _ => true,
            };
            if over {
                state.kept.pending.retain(|p| p != pending);
                self.save(&state);
            }
            before
        };
        // The new numbers may take a moment.
        for read in 1..=READS {
            let said = self.world.ask(account, program, false);
            let stale = before
                .as_ref()
                .zip(said.as_ref().ok())
                .is_some_and(|(old, next)| {
                    old.mail == next.mail && old.limits == next.limits && old.cards == next.cards
                });
            if !stale {
                self.keep(&mut self.state(), account, said);
                break;
            }
            if read == READS {
                self.keep(&mut self.state(), account, Err(Failure::Unknown));
                break;
            }
            std::thread::sleep(PAUSE);
        }
        let mut state = self.state();
        state.spending = None;
        let gone = outcome == Outcome::Unsure && !state.kept.pending.contains(pending);
        if let View::Card(using) = &mut state.view {
            if using.pending == *pending {
                using.outcome = Some(if gone { Outcome::Gone } else { outcome });
            }
        }
        self.show(&mut state);
    }

    /// The key is typed: it is tried.
    fn enter(self: &Arc<Self>, state: &mut State) {
        let View::Key { account, .. } = state.view else {
            return;
        };
        if !state.has_key() {
            return;
        }
        let key = std::mem::take(&mut state.typed).trim().to_string();
        let _ = match account {
            Some(account) => self.sign_in(state, account, Some(key)),
            None => self.add(state, Service::OpenCode, Some(key)),
        };
    }

    /// Why not, if nothing is on its way now.
    fn add(
        self: &Arc<Self>,
        state: &mut State,
        service: Service,
        key: Option<String>,
    ) -> Result<(), String> {
        if state.kept.added.len() >= MOST {
            return Err(trf!(
                "最多添加 {MOST} 个账号",
                "You can add up to {MOST} accounts"
            ));
        }
        if state.signing.is_some() {
            return Err(BUSY.into());
        }
        // Not where there is a folder: whatever it is, it is not this one's.
        let free = |account: &Account| {
            let kept = &state.kept;
            !kept.added.contains(account)
                && !kept.unwanted.contains(account)
                && !self.store.of(*account).exists()
        };
        let mut all = (2..=u8::MAX).map(|number| Account { service, number });
        let account = all.find(free).ok_or(tr!(
            "暂时不能再添加这一家的账号",
            "Couldn’t add another account for this service right now"
        ))?;
        // Until it is signed in, its folder is to go.
        state.kept.unwanted.insert(account);
        if !self.save(state) {
            state.kept.unwanted.remove(&account);
            state.view = View::Edit { more: false };
            state.note = Some(Note::Is(NOT_NOW));
            return Err(NOT_NOW.into());
        }
        self.sign_in(state, account, key)
    }

    /// The person signs in in the browser, which closes the panel: this goes on without it. Or they typed the `key`.
    fn sign_in(
        self: &Arc<Self>,
        state: &mut State,
        account: Account,
        key: Option<String>,
    ) -> Result<(), String> {
        let missing = || Failure::Missing.words(account.service);
        let program = self.program(account.service).ok_or_else(missing)?;
        if state.signing.is_some() || !account.added() {
            return Err(BUSY.into());
        }
        let stop = Arc::new(AtomicBool::new(false));
        state.signing = Some(Signing {
            account,
            page: None,
            passed: false,
            stop: stop.clone(),
        });
        state.note = None;
        state.view = View::Edit { more: false };
        let hub = self.clone();
        std::thread::spawn(move || {
            let signed = match key {
                Some(key) => hub.world.enter(account, &key),
                None => {
                    let page = |page| hub.page(page);
                    let dark = hub.remote.dark();
                    let show = Show { dark, page: &page };
                    hub.world.sign_in(account, &program, &stop, show)
                }
            };
            let said = signed.and_then(|()| hub.world.ask(account, &program, true));
            hub.signed_in(account, said, &stop);
        });
        Ok(())
    }

    /// The page to sign in with has a window, or is about to go.
    fn page(&self, page: Option<Page>) {
        let mut state = self.state();
        let open = state.open;
        let Some(signing) = &mut state.signing else {
            return;
        };
        signing.passed |= signing.page.is_some() && page.is_none();
        signing.page = page;
        if page.is_none() && open {
            // It has the keyboard, and can hand it on only as long as it is there.
            self.remote.front();
        }
        self.show(&mut state);
    }

    fn signed_in(&self, account: Account, said: Result<Said, Failure>, stop: &AtomicBool) {
        let mut state = self.state();
        state.signing = None;
        // Under the lock, as it is set: what was given up until now is.
        let stopped = stop.load(Ordering::Relaxed);
        let new = !state.kept.added.contains(&account);
        let twice = |mail: &str| {
            let same = |(a, r): (&Account, &Reading)| {
                *a != account && a.service == account.service && r.mail.as_deref() == Some(mail)
            };
            state.kept.said.iter().any(same)
        };
        let (note, level) = match &said {
            Ok(_) if new && stopped => (Note::Is(CANCELED), Level::Info),
            Ok(said) if new && said.mail.as_deref().is_some_and(twice) => {
                let mail = said.mail.as_deref().unwrap_or_default();
                (Note::Twice(mail.into()), Level::Warning)
            }
            Ok(said) => {
                let before = state.kept.clone();
                if new && state.shown().len() >= state.room() {
                    state.kept.off.insert(account);
                }
                state.kept.added.insert(account);
                state.kept.unwanted.remove(&account);
                if new && !self.save(&state) {
                    state.kept = before;
                    (Note::Is(NOT_ADDED), Level::Warning)
                } else {
                    let note = match &said.mail {
                        mail if new => {
                            let name = account.service.name();
                            Note::Added(mail.as_deref().unwrap_or(name).into())
                        }
                        _ if stopped => Note::Is(AFTER_ALL),
                        Some(mail) => Note::Again(mail.clone()),
                        None => Note::AgainWith(account.service),
                    };
                    (note, Level::Info)
                }
            }
            Err(_) if stopped => (Note::Is(CANCELED), Level::Info),
            Err(failure) if account.service.asked_here() => {
                (Note::Failed(account.service, *failure), Level::Warning)
            }
            Err(_) => (Note::Not(account.service), Level::Warning),
        };
        state.signed = Some(Signed {
            service: account.service,
            note: note.clone(),
            failed: level != Level::Info,
        });
        if !state.kept.added.contains(&account) {
            self.sweep(&mut state);
        } else if said.is_ok() {
            self.keep(&mut state, account, said);
        }
        // One that was begun in the settings is not what the panel is about.
        let elsewhere = state.settings && !matches!(state.view, View::Edit { .. });
        if !state.open || elsewhere {
            let words = note.words();
            if words.chars().count() > MAX_NOTICE {
                let brief = match level {
                    Level::Warning => tr!(
                        "这个账号已经在列表里了，请换一个账号登录",
                        "This account is already in the list. Sign in with a different account"
                    ),
                    _ if new => tr!("已添加账号", "Account added"),
                    _ => tr!("已重新登录", "Signed in again"),
                };
                self.remote.notify(brief, level);
            } else {
                self.remote.notify(&words, level);
            }
            if !state.open && state.kept.added.contains(&account) {
                state.view = View::Dials;
            }
        }
        state.note = Some(note);
        self.show(&mut state);
    }

    /// What there is to know of it, or why it is still there.
    fn remove(&self, state: &mut State, account: Account) -> Result<Option<Text>, Text> {
        // Its program may be at work in its folder.
        let busy = state.spending == Some(account) || state.now(account).busy;
        let signing = state.signing.as_ref().map(|s| s.account);
        if busy || signing == Some(account) {
            return Err(IN_USE);
        }
        let before = state.kept.clone();
        let kept = &mut state.kept;
        kept.added.remove(&account);
        kept.off.remove(&account);
        kept.said.remove(&account);
        kept.unwanted.insert(account);
        // Its sign-in goes only once nothing says that it is there.
        if !self.save(state) {
            state.kept = before;
            return Err(NOT_REMOVED);
        }
        state.now.remove(&account);
        self.sweep(state);
        let left = state.kept.unwanted.contains(&account);
        Ok(left.then_some(FILES_LEFT))
    }
}

/// A random UUID, of version 4.
fn key() -> String {
    // The standard library seeds each from the system's random numbers.
    let random = || RandomState::new().build_hasher().finish();
    let (high, low) = (random(), random());
    let high = high & !0xf000 | 0x4000;
    let low = low & !(0b11 << 62) | 1 << 63;
    let (a, b, c) = (high >> 32, high >> 16 & 0xffff, high & 0xffff);
    let (d, e) = (low >> 48, low & 0xffff_ffff_ffff);
    format!("{a:08x}-{b:04x}-{c:04x}-{d:04x}-{e:012x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::{Card, Limit};
    use crate::testing::{lock, Folder, World};
    use ft_plugin_guest::core::protocol::{
        FromPlugin, Gauge, Glow, GlowLook, Ring, MAX_GAUGE_TEXT,
    };
    use ft_plugin_guest::core::ui::{Dial, DialLine, Kind, Tree};
    use ft_plugin_guest::sent;
    use std::os::windows::fs::OpenOptionsExt;
    use std::time::Instant;

    const NOW: u64 = 1_798_200_000;
    const DAY: u64 = 86_400;
    const WEEK: u32 = 10_080;
    /// Of a card's last day, as long as nothing else was chosen.
    const GLOW: Glow = Glow {
        step: 3,
        left: 24,
        of: 72,
        look: GlowLook::Stripes,
    };
    const CLAUDE: Account = Account {
        service: Service::Claude,
        number: 1,
    };
    const CODEX: Account = Account {
        service: Service::ChatGpt,
        number: 1,
    };
    const GROK: Account = Account {
        service: Service::Grok,
        number: 1,
    };
    const ANTIGRAVITY: Account = Account {
        service: Service::Antigravity,
        number: 1,
    };
    const SECOND: Account = Account {
        service: Service::Antigravity,
        number: 2,
    };

    fn said(mail: &str, limits: Vec<Limit>) -> Said {
        Said {
            limits,
            mail: (!mail.is_empty()).then(|| mail.into()),
            ..Said::default()
        }
    }

    fn week(left: f64) -> Limit {
        Limit::new(WEEK, left, None)
    }

    fn with_card(left: f64, cards: &[(&str, u64)]) -> Said {
        let card = |(id, after): &(&str, u64)| Card {
            id: Some((*id).into()),
            expires: Some(NOW + after),
        };
        Said {
            cards: cards.iter().map(card).collect(),
            listed: true,
            ..said("a@example.com", vec![week(left)])
        }
    }

    fn world(says: &[(Account, Result<Said, Failure>)]) -> Arc<World> {
        let world = World::default();
        world.now.store(NOW, Ordering::Relaxed);
        lock(&world.says).extend(says.iter().cloned());
        Arc::new(world)
    }

    fn hub(folder: &Folder, world: &Arc<World>) -> Arc<Hub> {
        let store = Store::new(folder.0.clone());
        // As a FinalTools that has a ring for each account.
        let remote = Remote::default();
        Hub::begin(store, Box::new(world.clone()), remote, false, false)
    }

    /// As one that has a ring for each service, and no page for the settings.
    fn stacked(folder: &Folder, world: &Arc<World>) -> Arc<Hub> {
        let store = Store::new(folder.0.clone());
        let remote = Remote::default();
        Hub::begin(store, Box::new(world.clone()), remote, true, false)
    }

    #[derive(Default)]
    struct Seen {
        gauges: Vec<Gauge>,
        tree: Option<Tree>,
        notes: Vec<String>,
    }

    impl Seen {
        fn words(&self) -> Vec<&str> {
            self.gauges.iter().map(|g| g.text.as_str()).collect()
        }

        fn dials(&self) -> &[Dial] {
            let dials = self.tree.as_ref().and_then(|t| t.find("dials"));
            match dials.map(|n| &n.kind) {
                Some(Kind::Dials { dials, .. }) => dials,
                other => panic!("{other:?}"),
            }
        }

        fn has(&self, id: &str) -> bool {
            self.tree.as_ref().unwrap().find(id).is_some()
        }

        fn text(&self, id: &str) -> &str {
            match self.tree.as_ref().unwrap().find(id).map(|n| &n.kind) {
                Some(Kind::Text { text, .. }) => text,
                other => panic!("{id}: {other:?}"),
            }
        }
    }

    /// Waits until nothing goes on any more; what was sent last.
    fn settled(hub: &Hub) -> Seen {
        let by = Instant::now() + Duration::from_secs(20);
        let busy = |s: &State| {
            s.now.values().any(|of| of.busy) || s.spending.is_some() || s.signing.is_some()
        };
        while busy(&hub.state()) {
            assert!(Instant::now() < by);
            std::thread::sleep(Duration::from_millis(2));
        }
        seen()
    }

    fn seen() -> Seen {
        let mut seen = Seen::default();
        for (message, payload) in sent() {
            assert_eq!(message.check(payload.len()), Ok(()));
            match message {
                FromPlugin::Gauges { gauges } => seen.gauges = gauges,
                FromPlugin::Ui { tree } => seen.tree = Some(tree),
                FromPlugin::Notify { text, .. } => seen.notes.push(text),
                FromPlugin::Picture { .. } | FromPlugin::Front => {}
                other => panic!("{other:?}"),
            }
        }
        seen
    }

    fn click(hub: &Arc<Hub>, id: &str) -> Seen {
        hub.event(&Event::Clicked { id: id.into() });
        settled(hub)
    }

    fn switch(hub: &Arc<Hub>, id: &str, on: bool) -> Seen {
        hub.event(&Event::Switched { id: id.into(), on });
        settled(hub)
    }

    fn lines(dial: &Dial) -> Vec<String> {
        let line = |l: &DialLine| format!("{} {}", l.left, l.right);
        dial.lines.iter().map(line).collect()
    }

    fn press(hub: &Arc<Hub>, account: Account, button: &str) {
        let (list, row, button) = ("dials".into(), account.to_string(), button.into());
        hub.event(&Event::RowButton { list, row, button });
    }

    #[test]
    fn returning_from_a_card_restores_the_other_dials_logo() {
        let folder = Folder::new();
        let world = world(&[
            (CODEX, Ok(with_card(24.0, &[("a", DAY)]))),
            (CLAUDE, Ok(said("c@example.com", vec![week(50.0)]))),
        ]);
        let hub = hub(&folder, &world);
        hub.open();
        let initial = settled(&hub);
        assert_eq!(initial.dials().len(), 2);
        // A card shows only ChatGPT. FinalTools releases the other icon.
        press(&hub, CODEX, "card");
        assert_eq!(seen().dials().len(), 1);
        press(&hub, CODEX, "back");
        let mut restored = false;
        for (message, payload) in sent() {
            match message {
                FromPlugin::Picture { picture } => {
                    assert_eq!(picture.0, draw::logo(Service::Claude, hub.remote.dark()));
                    assert_eq!(payload, Service::Claude.logo(hub.remote.dark()));
                    restored = true;
                }
                FromPlugin::Ui { tree } => {
                    assert!(restored);
                    assert_eq!(shown_pictures::shown(&tree).len(), 2);
                    return;
                }
                _ => {}
            }
        }
        panic!("the dials did not return");
    }

    /// The logos FinalTools has after each step, of which none may be a blank square: it lets go of what a tree does not show,
    /// and of all of them with the panel.
    #[test]
    fn every_way_back_to_a_page_brings_its_logos() {
        let folder = Folder::new();
        let world = world(&[
            (CODEX, Ok(with_card(24.0, &[("a", DAY)]))),
            (CLAUDE, Ok(said("c@example.com", vec![week(50.0)]))),
            (GROK, Ok(said("", vec![week(76.0)]))),
            (ANTIGRAVITY, Ok(said("g@example.com", vec![week(87.0)]))),
        ]);
        let hub = hub(&folder, &world);
        let wait = || {
            let by = Instant::now() + Duration::from_secs(20);
            while hub.state().now.values().any(|of| of.busy) {
                assert!(Instant::now() < by);
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let mut screen = shown_pictures::Screen::default();
        let mut sees = |logos: usize| {
            wait();
            screen.take(&sent());
            assert!(screen.blank().is_empty());
            assert_eq!(screen.pictures().count(), logos);
        };
        let clicked = |id: &str| hub.event(&Event::Clicked { id: id.into() });
        hub.open();
        sees(4);
        press(&hub, CODEX, "card");
        sees(1);
        press(&hub, CODEX, "back");
        sees(4);
        for _ in 0..2 {
            clicked("edit");
            sees(4);
            clicked("remind");
            sees(1);
            // Another theme, on a page with one of them, and then on one with all.
            hub.theme();
            sees(1);
            clicked("edit");
            sees(4);
            clicked("done");
            sees(4);
            hub.theme();
            sees(4);
        }
        // The panel goes in the middle of a card, and comes again with nothing kept for it.
        press(&hub, CODEX, "card");
        sees(1);
        hub.close();
        hub.look(true);
        wait();
        assert_eq!(seen().tree, None);
        screen = shown_pictures::Screen::default();
        hub.open();
        wait();
        screen.take(&sent());
        assert_eq!((screen.blank(), screen.pictures().count()), (vec![], 4));
    }

    #[test]
    fn a_gauge_says_each_limit_on_a_line_of_its_card() {
        let folder = Folder::new();
        let five = Limit::new(300, 18.0, Some(NOW + 3_600));
        let long = Limit::new(WEEK, 61.0, Some(NOW + 5 * DAY));
        let mail = format!("{}\n@example.com", "a".repeat(100));
        let world = world(&[
            (CLAUDE, Ok(said("a@example.com", vec![five, long]))),
            (CODEX, Ok(with_card(24.0, &[("x", DAY)]))),
            (GROK, Err(Failure::Silent)),
            (ANTIGRAVITY, Ok(said(&mail, vec![week(87.0)]))),
        ]);
        let hub = hub(&folder, &world);
        let first = settled(&hub);
        let card = |seen: &Seen, k: usize| seen.gauges[k].card.clone().unwrap();
        assert_eq!(card(&first, 0).foot, "正在查询……");
        hub.look(false);
        let now = settled(&hub);
        assert!(now.gauges.iter().all(|g| g.card.as_ref().unwrap().fits()));
        let claude = card(&now, 0);
        assert_eq!(
            [&*claude.title, &claude.subtitle],
            ["Claude", "a@example.com"]
        );
        let said: Vec<_> = claude
            .lines
            .iter()
            .map(|l| [&*l.left, &l.right, &l.note])
            .collect();
        let wanted = [
            ["本周", "剩 61%", "距重置5天 · 比匀速多用10%"],
            ["5 小时", "剩 18%", "距重置1小时 · 比匀速多用2%"],
        ];
        assert_eq!(said, wanted);
        let rings: Vec<Ring> = claude.lines.iter().filter_map(|l| l.ring).collect();
        assert_eq!(rings, now.gauges[0].rings);
        assert_eq!([rings[0].mark, rings[1].mark], [Some(71), Some(20)]);
        assert_eq!(claude.foot, "");
        assert_eq!(card(&now, 1).foot, "重置卡还剩 24 小时");
        let grok = card(&now, 2);
        assert_eq!((grok.lines.len(), &*grok.foot), (0, "Grok CLI 没有回应"));
        // It has room for so much of an address, and for one line.
        let mail = card(&now, 3).subtitle;
        assert_eq!(mail.chars().count(), MAX_GAUGE_TEXT);
        assert!(mail.ends_with("a…"));

        world.now.store(NOW + 3_000, Ordering::Relaxed);
        lock(&world.says).insert(CODEX, Err(Failure::Unknown));
        lock(&world.says).insert(ANTIGRAVITY, Err(Failure::Unknown));
        let old = click(&hub, "again");
        let foot = "重置卡还剩 23 小时 · 今天 12:00 查到";
        assert_eq!(card(&old, 1).foot, foot);
        let foot = "没有从 Antigravity CLI 查到额度，这是今天 12:00 的";
        assert_eq!(card(&old, 3).foot, foot);
    }

    fn asked(world: &World) -> Vec<Account> {
        let asked = std::mem::take(&mut *lock(&world.asked));
        let mut asked: Vec<_> = asked.into_iter().map(|(account, _)| account).collect();
        asked.sort();
        asked
    }

    #[test]
    fn a_setting_that_could_not_be_written_is_not_shown_as_changed() {
        let folder = Folder::new();
        let world = world(&[(CODEX, Ok(with_card(24.0, &[("a", DAY)])))]);
        let hub = hub(&folder, &world);
        hub.open();
        settled(&hub);
        std::fs::create_dir(folder.0.join("kept.json.new")).unwrap();
        let before = hub.state().kept.clone();
        let switched = switch(&hub, "codex", false);
        assert!(switched.notes[0].contains("保存不了"));
        hub.event(&Event::Chosen {
            id: "days".into(),
            option: "7".into(),
        });
        assert!(settled(&hub).notes[0].contains("保存不了"));
        assert_eq!(hub.state().kept, before);
    }

    #[test]
    fn expired_numbers_do_not_mean_a_lookup_is_running() {
        let folder = Folder::new();
        let limit = Limit::new(WEEK, 76.0, Some(NOW + 1));
        let world = world(&[(CLAUDE, Ok(said("", vec![limit])))]);
        let hub = hub(&folder, &world);
        hub.open();
        settled(&hub);
        world.now.store(NOW + 2, Ordering::Relaxed);
        hub.look(false);
        let page = settled(&hub);
        assert_eq!(asked(&world), [CLAUDE]);
        assert!(page.words()[0].contains("待更新"));
        assert_eq!(page.dials()[0].label, "待更新");
    }

    #[test]
    fn sign_in_notices_fit_and_a_late_stop_is_not_an_addition() {
        let folder = Folder::new();
        let world = world(&[]);
        let hub = hub(&folder, &world);
        let mail = format!("{}@example.com", "a".repeat(242));
        let reply = || Ok(said(&mail, vec![week(42.0)]));
        hub.signed_in(SECOND, reply(), &AtomicBool::new(false));
        assert_eq!(settled(&hub).notes, ["已添加账号"]);
        hub.signed_in(SECOND, reply(), &AtomicBool::new(true));
        assert_eq!(settled(&hub).notes, ["取消前已完成登录，额度已更新"]);
    }

    #[test]
    fn programs_are_asked_when_the_person_looks_and_not_too_often() {
        let folder = Folder::new();
        let five_days = Limit::new(WEEK, 76.0, Some(NOW + 5 * DAY));
        let both = vec![Limit::new(300, 8.0, Some(NOW + 3_600)), week(30.0)];
        let world = world(&[
            (CLAUDE, Ok(said("", vec![five_days]))),
            (GROK, Err(Failure::Silent)),
            (ANTIGRAVITY, Ok(said("a@example.com", both))),
        ]);
        let hub = hub(&folder, &world);
        // Each that is there has its place, though nothing is known: without one, the plug-in is not told of a look.
        let first = settled(&hub);
        assert_eq!(first.gauges.len(), 3);
        assert!(first.gauges.iter().all(|g| g.rings.is_empty()));
        assert_eq!(asked(&world), []);

        hub.look(false);
        let now = settled(&hub);
        assert_eq!(asked(&world), [CLAUDE, GROK, ANTIGRAVITY]);
        let words = [
            "Claude 本周剩 76% · 距重置5天",
            "Grok CLI 没有回应",
            "Antigravity 本周剩 30%，5 小时剩 8% · a@example.com",
        ];
        assert_eq!(now.words(), words);
        let rings = |g: &Gauge| {
            let rings = g.rings.iter().map(|r| (r.value, r.level));
            rings.collect::<Vec<_>>()
        };
        assert_eq!(rings(&now.gauges[0]), [(76, Level::Info)]);
        assert_eq!(rings(&now.gauges[1]), []);
        let two = [(30, Level::Warning), (8, Level::Error)];
        assert_eq!(rings(&now.gauges[2]), two);
        assert_eq!(now.tree, None, "no panel is open");

        // A minute for the one that failed, five for the others.
        let at = |after: u64| {
            world.now.store(NOW + after, Ordering::Relaxed);
            hub.look(false);
            settled(&hub);
            asked(&world)
        };
        assert_eq!(at(59), []);
        assert_eq!(at(60), [GROK]);
        assert_eq!(at(300), [CLAUDE, GROK, ANTIGRAVITY]);
        // One of its limits starts anew: what is shown of it is over.
        lock(&world.says).remove(&GROK);
        let soon = Limit::new(300, 50.0, Some(NOW + 400));
        lock(&world.says).insert(ANTIGRAVITY, Ok(said("a@example.com", vec![soon])));
        assert_eq!(at(600), [CLAUDE, ANTIGRAVITY]);
        assert_eq!(at(660), [ANTIGRAVITY]);
    }

    #[test]
    fn what_was_said_last_is_there_with_the_next_process() {
        let folder = Folder::new();
        let world = world(&[(CODEX, Ok(said("", vec![week(26.0)])))]);
        let first = hub(&folder, &world);
        first.look(false);
        settled(&first);
        let next = hub(&folder, &world);
        assert_eq!(settled(&next).words(), ["ChatGPT 本周剩 26%"]);
        asked(&world);
        next.look(false);
        settled(&next);
        assert_eq!(asked(&world), [], "it is known well enough");

        // It fails later: shown with its time, until nobody is signed in any more.
        world.now.store(NOW + 3_600, Ordering::Relaxed);
        lock(&world.says).insert(CODEX, Err(Failure::Unknown));
        next.open();
        let old = settled(&next);
        assert_eq!(old.words(), ["ChatGPT 本周剩 26% · 今天 12:00 查到"]);
        let dial = &old.dials()[0];
        assert_eq!((dial.note.as_str(), dial.pale), ("今天 12:00 的数据", true));
        assert_eq!(old.text("when"), "没有从 Codex 查到额度");
        lock(&world.says).insert(CODEX, Err(Failure::SignedOut));
        let out = click(&next, "again");
        assert_eq!(out.words(), ["Codex 没有用订阅账号登录"]);
        let dial = &out.dials()[0];
        let wanted = ("没有登录", "在终端运行 codex\n登录后按「更新」");
        assert_eq!((dial.label.as_str(), dial.note.as_str()), wanted);
        let kept = Store::new(folder.0.clone()).read();
        assert_eq!(kept, Some(Kept::default()));
    }

    #[test]
    fn an_address_that_takes_long_is_asked_for_now_and_then() {
        let folder = Folder::new();
        let world = world(&[(ANTIGRAVITY, Ok(said("a@example.com", vec![week(50.0)])))]);
        let hub = hub(&folder, &world);
        let look = |after: u64, all: bool| {
            world.now.store(NOW + after, Ordering::Relaxed);
            hub.look(all);
            settled(&hub);
            std::mem::take(&mut *lock(&world.asked))
        };
        assert_eq!(look(0, false), [(ANTIGRAVITY, true)]);
        // It says none where it was not asked: the one before stays.
        lock(&world.says).insert(ANTIGRAVITY, Ok(said("", vec![week(50.0)])));
        assert_eq!(look(300, false), [(ANTIGRAVITY, false)]);
        let kept = Store::new(folder.0.clone()).read().unwrap();
        let mail = kept.said[&ANTIGRAVITY].mail.as_deref();
        assert_eq!(mail, Some("a@example.com"));
        assert_eq!(look(400, true), [(ANTIGRAVITY, true)]);
        assert_eq!(look(ADDRESS, false), [(ANTIGRAVITY, true)]);
    }

    #[test]
    fn the_panel_tells_and_switches() {
        let folder = Folder::new();
        let five = Limit::new(300, 18.0, None);
        let world = world(&[
            (CLAUDE, Ok(said("a@example.com", vec![week(64.0), five]))),
            (GROK, Ok(said("", vec![week(76.0)]))),
        ]);
        let hub = hub(&folder, &world);
        hub.open();
        let now = settled(&hub);
        let [claude, grok] = now.dials() else {
            panic!("two dials")
        };
        // The long limit is the number.
        let number = [&claude.value, &claude.unit, &claude.label];
        assert_eq!(number, ["64", "%", "本周剩余"]);
        assert_eq!((claude.level, claude.rings.len()), (Level::Info, 2));
        let line = &claude.lines[0];
        let line = (line.left.as_str(), line.right.as_str(), line.level);
        assert_eq!(line, ("5 小时", "18%", Level::Error));
        assert_eq!([&claude.subtitle, &grok.subtitle], ["a@example.com", " "]);
        assert_eq!(now.text("when"), "刚刚更新");

        let edit = click(&hub, "edit");
        assert_eq!(edit.text("whose.claude"), "a@example.com");
        assert_eq!(edit.text("whose.grok"), "账号由 Grok CLI 登录");
        let missing = "没有找到 Codex，装好并登录后就会出现";
        assert_eq!(edit.text("whose.codex"), missing);
        let more = click(&hub, "add");
        let new = ["claude", "codex", "grok", "opencode"].map(|s| more.has(&format!("new.{s}")));
        assert_eq!(new, [false, false, false, true], "it needs no program");
        click(&hub, "less");
        asked(&world);
        assert_eq!(switch(&hub, "claude", false).gauges.len(), 1);
        click(&hub, "again");
        assert_eq!(asked(&world), [GROK], "the other is off");
        assert_eq!(switch(&hub, "claude", true).gauges.len(), 2);
        switch(&hub, "claude", false);
        switch(&hub, "grok", false);
        let none = click(&hub, "done");
        assert!(none.gauges.is_empty() && none.has("none"));
        hub.close();
        hub.look(true);
        assert_eq!(settled(&hub).tree, None);
    }

    #[test]
    fn five_accounts_are_shown_with_their_addresses() {
        let folder = Folder::new();
        let world = world(&[
            (CLAUDE, Ok(said("c@example.com", vec![week(64.0)]))),
            (CODEX, Ok(with_card(24.0, &[("x", DAY), ("y", 9 * DAY)]))),
            (GROK, Ok(said("", vec![week(76.0)]))),
            (ANTIGRAVITY, Ok(said("one@example.com", vec![week(87.0)]))),
            (
                SECOND,
                Ok(said("two.of.them@example.com", vec![week(42.0)])),
            ),
        ]);
        let kept = r#"{"added":["agy-2"]}"#;
        std::fs::write(folder.0.join("kept.json"), kept).unwrap();
        let hub = hub(&folder, &world);
        hub.open();
        let now = settled(&hub);
        let badges: Vec<_> = now.gauges.iter().map(|g| g.badge.as_str()).collect();
        assert_eq!(badges, ["", "", "", "On", "Tw"]);
        let glows: Vec<_> = now.gauges.iter().map(|g| g.glow).collect();
        assert_eq!(glows, [None, Some(GLOW), None, None, None]);
        let codex = "ChatGPT 本周剩 24% · 重置卡还剩 24 小时 · a@example.com";
        assert_eq!(now.words()[1], codex);
        let mails: Vec<_> = now.dials().iter().map(|d| d.subtitle.as_str()).collect();
        let wanted = [
            "c\n@example.com",
            "a\n@example.com",
            " \n ",
            "one\n@example.com",
            "two.of.them\n@example.com",
        ];
        assert_eq!(mails, wanted);
        let codex = &now.dials()[1];
        assert_eq!(
            (codex.buttons[0].label.as_str(), codex.buttons[0].glow),
            ("重置卡 ×2", Some(GLOW))
        );
        assert_eq!(codex.foot, "还剩 24 小时");

        // Where two begin alike, what tells them apart does.
        for (one, two, badges) in [
            ("other", "one", ["Ot", "On"]),
            ("demo.work", "demo.team", ["Dw", "Dt"]),
            ("a", "b", ["A", "B"]),
            // One goes on where the other ends, and the same address elsewhere.
            ("demo", "demo2", ["D", "D2"]),
            ("demo", "demo", ["1", "2"]),
        ] {
            let mails = [
                (ANTIGRAVITY, format!("{one}@example.com")),
                (SECOND, format!("{two}@example.org")),
            ];
            for (account, mail) in mails {
                lock(&world.says).insert(account, Ok(said(&mail, vec![week(42.0)])));
            }
            world.now.fetch_add(DAY, Ordering::Relaxed);
            let now = click(&hub, "again");
            assert_eq!([&now.gauges[3].badge, &now.gauges[4].badge], badges);
        }
    }

    #[test]
    fn a_card_reminds_when_and_how_the_person_wants() {
        let folder = Folder::new();
        let world = world(&[(CODEX, Ok(with_card(24.0, &[("x", 5 * DAY)])))]);
        let first = hub(&folder, &world);
        first.open();
        assert_eq!(settled(&first).gauges[0].glow, None);
        let choose = |id: &str, option: &str| {
            let (id, option) = (id.into(), option.into());
            first.event(&Event::Chosen { id, option });
            seen()
        };
        let steps = |seen: &Seen| -> Vec<_> {
            let glows = seen.dials().iter().map(|d| d.buttons[0].glow.unwrap());
            glows.map(|g| (g.step, g.left, g.look)).collect()
        };
        click(&first, "edit");
        let page = click(&first, "remind");
        let look = GlowLook::Stripes;
        assert_eq!(steps(&page), [(1, 72, look), (2, 48, look), (3, 19, look)]);
        // The examples do nothing.
        let row = "example-3".into();
        let (list, button) = ("dials".into(), "example".into());
        first.event(&Event::RowButton { list, row, button });
        assert_eq!(seen().tree, None);

        let page = choose("days", "5");
        let glow = Glow {
            step: 1,
            left: 120,
            of: 120,
            look,
        };
        assert_eq!(page.gauges[0].glow, Some(glow));
        assert_eq!(steps(&page)[0], (1, 120, look));
        let page = choose("look", "count");
        let look = GlowLook::Count;
        assert_eq!(page.gauges[0].glow, Some(Glow { look, ..glow }));
        assert_eq!(steps(&choose("days", "2")), [(2, 48, look), (3, 19, look)]);
        assert_eq!(steps(&choose("days", "1")), [(3, 19, look)]);
        let none = choose("days", "0");
        assert!(none.gauges[0].glow.is_none() && none.has("none") && !none.has("dials"));
        choose("days", "4");
        assert_eq!(first.state().kept.remind.days, 0);
        choose("days", "7");
        assert!(click(&first, "edit").has("remind"));

        let again = hub(&folder, &world);
        let remind = again.state().kept.remind;
        assert_eq!((remind.days, remind.look), (7, look));
        // Not what this version has.
        let kept = r#"{"remind":{"days":200,"look":"later"}}"#;
        std::fs::write(folder.0.join("kept.json"), kept).unwrap();
        let kept = hub(&folder, &world).state().kept.remind;
        assert_eq!(kept, Default::default());
    }

    /// The world answers as told; no real card is near.
    #[test]
    fn a_card_is_used_once_and_only_when_it_was_confirmed() {
        let folder = Folder::new();
        let before = with_card(24.0, &[("later", 9 * DAY), ("soon", DAY)]);
        let world = world(&[(CODEX, Ok(before))]);
        let hub = hub(&folder, &world);
        hub.open();
        settled(&hub);
        // Not from the first press, and not where nobody was asked.
        press(&hub, CODEX, "use");
        press(&hub, CODEX, "card");
        let ask = settled(&hub);
        let [dial] = ask.dials() else {
            panic!("one dial")
        };
        assert_eq!(dial.title, "使用 1 张重置卡？");
        assert_eq!(dial.subtitle, "ChatGPT · a@example.com");
        let wanted = [
            "本周额度 24% → 100%",
            "重置卡 2 张 → 1 张",
            "这张到期 明天 12:00",
        ];
        assert_eq!(lines(dial), wanted);
        assert_eq!(dial.note, "用掉后不能撤回，每周重置的时间也会改变");
        assert_eq!(*lock(&world.used), []);

        let querying = lock(&world.asked);
        hub.look(true);
        assert!(hub.state().now(CODEX).busy);
        press(&hub, CODEX, "use");
        assert!(hub.state().spending.is_none());
        drop(querying);
        settled(&hub);

        // No answer: the key stays, through a new process too. The use goes on until the outcomes are let go of, so
        // the second press and the way back come while it does.
        let mut held = lock(&world.outcomes);
        *held = vec![Outcome::Unsure, Outcome::Unsent, Outcome::Reset];
        press(&hub, CODEX, "use");
        press(&hub, CODEX, "use");
        press(&hub, CODEX, "back");
        hub.look(true);
        assert!(!hub.state().now(CODEX).busy);
        drop(held);
        let unsure = settled(&hub);
        let dial = &unsure.dials()[0];
        assert_eq!(dial.title, "没有收到确认");
        assert_eq!(lines(dial)[0], "重置卡 不知道有没有用掉");
        assert_eq!(dial.note, "再按一次只会确认同一张，不会多用一张");
        let used = lock(&world.used).clone();
        assert_eq!(used.len(), 1, "a second press does nothing");
        assert_eq!(used[0].card.as_deref(), Some("soon"));
        assert_eq!(used[0].mail, "a@example.com");
        let store = Store::new(folder.0.clone());
        assert_eq!(store.read().unwrap().pending, used);
        press(&hub, CODEX, "use");
        let unsent = settled(&hub);
        let dial = &unsent.dials()[0];
        assert_eq!(dial.title, "这次没有问成");
        assert_eq!(lines(dial), ["重置卡 还是不知道有没有用掉"]);
        assert_eq!(store.read().unwrap().pending, used);

        let next = self::hub(&folder, &world);
        next.open();
        settled(&next);
        press(&next, CODEX, "card");
        let again = settled(&next);
        let dial = &again.dials()[0];
        assert_eq!(dial.title, "再确认一次？");
        let wanted = ["上次 没有收到 Codex 的确认", "这张到期 明天 12:00"];
        assert_eq!(lines(dial), wanted);
        lock(&world.says).insert(CODEX, Ok(with_card(100.0, &[("later", 9 * DAY)])));
        press(&next, CODEX, "use");
        let done = settled(&next);
        let dial = &done.dials()[0];
        assert_eq!(dial.title, "已经重置");
        assert_eq!(lines(dial), ["本周额度 100%", "重置卡 还有 1 张"]);
        assert_eq!((dial.id.as_str(), dial.rings[0].value), ("codex", 100));
        let used = lock(&world.used).clone();
        assert!(
            used.len() == 3 && used.iter().all(|u| *u == used[0]),
            "one key"
        );
        assert!(store.read().unwrap().pending.is_empty());

        // It came to an end with no panel there: the next one says so, and only that one.
        press(&next, CODEX, "back");
        press(&next, CODEX, "card");
        *lock(&world.outcomes) = vec![Outcome::NoCard];
        let held = lock(&world.outcomes);
        press(&next, CODEX, "use");
        next.close();
        drop(held);
        settled(&next);
        next.open();
        assert_eq!(settled(&next).dials()[0].title, "没有可用的重置卡");
        next.close();
        next.open();
        assert_eq!(settled(&next).dials()[0].title, "ChatGPT");

        // The next one is another use.
        press(&next, CODEX, "back");
        press(&next, CODEX, "card");
        *lock(&world.outcomes) = vec![Outcome::Nothing];
        press(&next, CODEX, "use");
        let nothing = settled(&next);
        assert_eq!(nothing.dials()[0].title, "现在用不了");
        assert_eq!(lines(&nothing.dials()[0])[1], "重置卡 没有用掉");
        assert_ne!(lock(&world.used)[4].key, used[0].key);
    }

    #[test]
    fn codex_must_name_the_owner_of_each_new_reading() {
        let folder = Folder::new();
        let world = world(&[(CODEX, Ok(with_card(24.0, &[("a", DAY)])))]);
        let hub = hub(&folder, &world);
        hub.open();
        assert_eq!(settled(&hub).dials()[0].subtitle, "a@example.com");

        let mut unknown = with_card(51.0, &[("b", DAY)]);
        unknown.mail = None;
        lock(&world.says).insert(CODEX, Ok(unknown));
        let seen = click(&hub, "again");
        let dial = &seen.dials()[0];
        assert_eq!(dial.value, "51");
        assert!(dial.subtitle.is_empty() && !dial.buttons[0].enabled);
        let kept = Store::new(folder.0.clone()).read().unwrap();
        assert_eq!(kept.said[&CODEX].mail, None);
        press(&hub, CODEX, "card");
        assert_eq!(settled(&hub).dials()[0].title, "ChatGPT");
    }

    #[test]
    fn a_confirmed_reset_does_not_report_the_previous_numbers() {
        let before = with_card(24.0, &[("a", DAY)]);
        for (outcome, reply) in [
            (Outcome::Reset, Err(Failure::Silent)),
            (Outcome::Already, Ok(before.clone())),
            (Outcome::Reset, Err(Failure::SignedOut)),
        ] {
            let folder = Folder::new();
            let world = world(&[(CODEX, Ok(before.clone()))]);
            let hub = hub(&folder, &world);
            hub.open();
            settled(&hub);
            press(&hub, CODEX, "card");
            *lock(&world.outcomes) = vec![outcome];
            lock(&world.says).insert(CODEX, reply);
            press(&hub, CODEX, "use");
            let seen = settled(&hub);
            let dial = &seen.dials()[0];
            assert_eq!(dial.title, "已经重置");
            assert!(dial.note.contains("更新"), "{}", dial.note);
            assert_eq!(lines(dial), ["新的额度 还没有查到"]);
            assert!(dial.rings.is_empty() && seen.gauges[0].rings.is_empty());
            let kept = Store::new(folder.0.clone()).read().unwrap();
            assert!(kept.pending.is_empty() && !kept.said.contains_key(&CODEX));
        }
    }

    #[test]
    fn reset_numbers_belong_to_the_account_that_used_the_card() {
        for mail in [None, Some("b@example.com"), Some("a@example.com")] {
            let folder = Folder::new();
            let world = world(&[(CODEX, Ok(with_card(100.0, &[("a", DAY)])))]);
            let hub = hub(&folder, &world);
            hub.open();
            settled(&hub);
            press(&hub, CODEX, "card");
            *lock(&world.outcomes) = vec![Outcome::Already];
            let mut reply = with_card(100.0, &[]);
            reply.mail = mail.map(String::from);
            lock(&world.says).insert(CODEX, Ok(reply));
            press(&hub, CODEX, "use");
            let seen = settled(&hub);
            let dial = &seen.dials()[0];
            assert_eq!(dial.title, "已经重置");
            if mail == Some("a@example.com") {
                assert_eq!(lines(dial), ["本周额度 100%", "重置卡 没有了"]);
            } else {
                assert!(dial.rings.is_empty());
                assert_eq!(lines(dial), ["新的额度 还没有查到"]);
            }
        }
    }

    #[test]
    fn a_card_that_is_gone_is_not_asked_about_again_nor_told_as_used() {
        let folder = Folder::new();
        let world = world(&[(CODEX, Ok(with_card(24.0, &[("a", DAY)])))]);
        let hub = hub(&folder, &world);
        hub.open();
        settled(&hub);
        press(&hub, CODEX, "card");
        *lock(&world.outcomes) = vec![Outcome::Unsure];
        lock(&world.says).insert(CODEX, Ok(with_card(100.0, &[])));
        press(&hub, CODEX, "use");
        assert_eq!(settled(&hub).dials()[0].title, "这张重置卡不在了");
        let store = Store::new(folder.0.clone());
        let pending = || store.read().unwrap().pending;
        assert_eq!(pending(), []);

        // It is found out while the person is asked to try again.
        let look = |said: Said| {
            lock(&world.says).insert(CODEX, Ok(said));
            hub.look(true);
            settled(&hub)
        };
        press(&hub, CODEX, "back");
        look(with_card(24.0, &[("c", DAY)]));
        press(&hub, CODEX, "card");
        *lock(&world.outcomes) = vec![Outcome::Unsure];
        press(&hub, CODEX, "use");
        assert_eq!(settled(&hub).dials()[0].title, "没有收到确认");
        assert_eq!(pending().len(), 1);
        // A mere number says nothing of this one.
        let counted = Said {
            cards: vec![Card::default()],
            listed: false,
            ..with_card(24.0, &[])
        };
        assert_eq!(look(counted).dials()[0].title, "没有收到确认");
        assert_eq!(pending().len(), 1);
        // Nor does what is somebody's nobody knows.
        let nobody = Said {
            mail: None,
            ..with_card(24.0, &[("d", DAY)])
        };
        let unknown = look(nobody);
        assert_eq!(unknown.dials()[0].title, "没有收到确认");
        assert!(!unknown.dials()[0].buttons[1].enabled);
        let gone = look(with_card(24.0, &[("d", DAY)]));
        assert_eq!(gone.dials()[0].title, "这张重置卡不在了");
        press(&hub, CODEX, "use");
        settled(&hub);
        assert_eq!((lock(&world.used).len(), pending().len()), (2, 0));

        // One without a name is gone when there is none.
        press(&hub, CODEX, "back");
        let counted = Said {
            cards: vec![Card::default()],
            listed: false,
            ..with_card(24.0, &[])
        };
        look(counted);
        press(&hub, CODEX, "card");
        *lock(&world.outcomes) = vec![Outcome::Unsure];
        press(&hub, CODEX, "use");
        settled(&hub);
        assert_eq!(pending().len(), 1);
        let gone = look(with_card(24.0, &[]));
        assert_eq!(gone.dials()[0].title, "这张重置卡不在了");
        assert_eq!(pending().len(), 0);

        // Claude's are used on its page.
        let cards = with_card(50.0, &[("b", DAY)]);
        lock(&world.says).insert(CLAUDE, Ok(cards));
        press(&hub, CODEX, "back");
        click(&hub, "again");
        press(&hub, CLAUDE, "card");
        press(&hub, CLAUDE, "use");
        settled(&hub);
        assert_eq!(*lock(&world.browsed), [super::CLAUDE]);
        assert_eq!(lock(&world.used).len(), 3);
    }

    #[test]
    fn a_use_that_was_asked_for_is_not_forgotten_while_nothing_can_be_read() {
        let folder = Folder::new();
        let world = world(&[(CODEX, Ok(with_card(24.0, &[("a", DAY)])))]);
        let store = Store::new(folder.0.clone());
        let before = Pending {
            key: "the-key".into(),
            service: Service::ChatGpt,
            mail: "a@example.com".into(),
            card: Some("a".into()),
            expires: Some(NOW + DAY),
        };
        store.write(&Kept {
            pending: vec![before.clone()],
            ..Kept::default()
        });
        let file = folder.0.join("kept.json");
        let good = std::fs::read(&file).unwrap();
        std::fs::write(&file, "").unwrap();
        let hub = hub(&folder, &world);
        hub.open();
        settled(&hub);
        press(&hub, CODEX, "card");
        assert_eq!(settled(&hub).dials()[0].title, "使用 1 张重置卡？");
        std::fs::write(&file, good).unwrap();
        hub.look(false);
        settled(&hub);
        press(&hub, CODEX, "use");
        settled(&hub);
        assert_eq!(*lock(&world.used), []);
        press(&hub, CODEX, "card");
        assert_eq!(settled(&hub).dials()[0].title, "再确认一次？");
        *lock(&world.outcomes) = vec![Outcome::Reset];
        press(&hub, CODEX, "use");
        settled(&hub);
        assert_eq!(*lock(&world.used), [before]);
    }

    #[test]
    fn only_the_card_that_was_shown_is_used_and_only_for_who_was_shown() {
        let folder = Folder::new();
        let cards = with_card(24.0, &[("soon", 60), ("later", DAY)]);
        let world = world(&[(CODEX, Ok(cards.clone()))]);
        let hub = hub(&folder, &world);
        hub.open();
        settled(&hub);
        let title = || {
            press(&hub, CODEX, "use");
            settled(&hub).dials()[0].title.clone()
        };
        // It is over while the person thinks. The other is another question.
        press(&hub, CODEX, "card");
        world.now.store(NOW + 61, Ordering::Relaxed);
        assert_eq!(title(), "这张重置卡不在了");
        press(&hub, CODEX, "back");

        // Somebody else signs in meanwhile.
        press(&hub, CODEX, "card");
        let mut other = cards.clone();
        other.mail = Some("b@example.com".into());
        lock(&world.says).insert(CODEX, Ok(other));
        hub.look(true);
        let changed = settled(&hub);
        assert_eq!(changed.dials()[0].title, "账号换了");
        assert_eq!(title(), "账号换了");
        press(&hub, CODEX, "back");

        // It cannot be kept.
        press(&hub, CODEX, "card");
        std::fs::create_dir(folder.0.join("kept.json.new")).unwrap();
        assert_eq!(title(), "这次没有问成");
        std::fs::remove_dir(folder.0.join("kept.json.new")).unwrap();
        press(&hub, CODEX, "back");

        // Nobody says whose it is.
        lock(&world.says).insert(CODEX, Err(Failure::SignedOut));
        click(&hub, "again");
        let nobody = Said {
            mail: None,
            ..cards
        };
        lock(&world.says).insert(CODEX, Ok(nobody));
        let dials = click(&hub, "again");
        assert!(!dials.dials()[0].buttons[0].enabled);
        press(&hub, CODEX, "card");
        press(&hub, CODEX, "use");
        assert_eq!(settled(&hub).dials()[0].title, "ChatGPT");
        assert_eq!(*lock(&world.used), []);
        let kept = Store::new(folder.0.clone()).read().unwrap();
        assert_eq!(kept.pending, []);
    }

    #[test]
    fn what_cannot_be_read_is_left_as_it_is_until_the_person_begins_anew() {
        let folder = Folder::new();
        let one = said("one@example.com", vec![week(87.0)]);
        let two = said("two@example.com", vec![week(42.0)]);
        let world = world(&[(ANTIGRAVITY, Ok(one)), (SECOND, Ok(two))]);
        let store = Store::new(folder.0.clone());
        std::fs::create_dir_all(store.of(SECOND)).unwrap();
        let file = folder.0.join("kept.json");
        std::fs::write(&file, "{").unwrap();
        let hub = hub(&folder, &world);
        hub.open();
        let now = settled(&hub);
        assert_eq!(now.gauges.len(), 1);
        assert_eq!(now.text("when"), "读不了保存的设置，改动不会保存");
        click(&hub, "add");
        click(&hub, "new.agy");
        assert_eq!(std::fs::read(&file).unwrap(), b"{");
        assert!(store.of(SECOND).exists());

        click(&hub, "done");
        let anew = click(&hub, "restart");
        assert_eq!(anew.gauges.len(), 2, "the account that was added is there");
        assert!(!anew.has("restart"));
        assert!(store.read().unwrap().added.contains(&SECOND));
        let beside = folder.0.join(format!("kept.json.{NOW}.bad"));
        assert_eq!(std::fs::read(beside).unwrap(), b"{");

        // It was only held by another program for a while.
        let good = std::fs::read(&file).unwrap();
        std::fs::write(&file, "").unwrap();
        let next = self::hub(&folder, &world);
        next.open();
        assert!(settled(&next).has("restart"));
        std::fs::write(&file, good).unwrap();
        next.look(false);
        let back = settled(&next);
        assert!(!back.has("restart") && back.gauges.len() == 2);
    }

    #[test]
    fn a_service_has_one_ring_and_the_panel_small_cards() {
        let folder = Folder::new();
        let agy = |number| Account {
            service: Service::Antigravity,
            number,
        };
        let of = |name: &str, left, after| {
            let limit = Limit::new(WEEK, left, Some(NOW + after));
            Ok(said(&format!("{name}@example.com"), vec![limit]))
        };
        let world = world(&[
            (CLAUDE, of("claude", 40.0, 5 * DAY)),
            (CODEX, Ok(with_card(24.0, &[("x", DAY)]))),
            (ANTIGRAVITY, of("yohane", 80.0, 5 * DAY)),
            (SECOND, of("namewong", 64.0, 9 * 3_600)),
            (agy(3), of("studio", 12.0, 2 * DAY)),
            (agy(4), of("home", 91.0, 6 * DAY)),
        ]);
        let kept = r#"{"off":["grok"],"added":["agy-2","agy-3","agy-4"]}"#;
        std::fs::write(folder.0.join("kept.json"), kept).unwrap();
        let hub = stacked(&folder, &world);
        hub.open();
        let now = settled(&hub);
        let [claude, codex, front] = &now.gauges[..] else {
            panic!("{:?}", now.words());
        };
        assert_eq!((claude.badge.as_str(), claude.others.len()), ("", 0));
        assert_eq!((codex.glow, codex.halo), (Some(GLOW), None));
        assert_eq!(
            (front.badge.as_str(), front.halo),
            ("Na", Some(Level::Info))
        );
        assert_eq!(front.card.as_ref().unwrap().foot, "快重置，还剩很多");
        let each = front.others.iter();
        let others: Vec<_> = each
            .map(|o| (o.title.as_str(), o.note.as_str(), o.badge.as_str(), o.halo))
            .collect();
        let wanted = [
            (
                "studio · 12%",
                "快用完 · 距重置2天",
                "St",
                Some(Level::Error),
            ),
            ("yohane · 80%", "距重置5天", "Yo", None),
            ("home · 91%", "距重置6天", "Ho", None),
        ];
        assert_eq!(others, wanted);

        let cards = |seen: &Seen| {
            let tree = seen.tree.as_ref().unwrap();
            let Some(Kind::Dials { dials, rest, .. }) = tree.find("dials").map(|n| &n.kind) else {
                panic!("no dials");
            };
            let ids = |of: &[Dial]| of.iter().map(|d| d.id.clone()).collect::<Vec<_>>();
            (ids(dials), ids(rest), rest.clone())
        };
        let (large, rest, small) = cards(&now);
        assert_eq!(large, ["codex", "agy-2", "agy-3"]);
        assert_eq!(rest, ["claude", "agy", "agy-4"]);
        let first = (&small[0].title, &small[0].value, &small[0].note);
        assert_eq!(first, (&"claude".into(), &"40".into(), &"5天".into()));
        assert_eq!(now.dials()[0].buttons[0].label, "重置卡 ×1 · 还剩 24 小时");
        assert_eq!(now.dials()[1].foot, "快重置，还剩很多");

        // One that asks for something and has a card for later says so beside the time, for the button has the foot's place.
        lock(&world.says).insert(CODEX, Ok(with_card(12.0, &[("x", 20 * DAY)])));
        let seen = click(&hub, "again");
        let low = seen.dials().iter().find(|d| d.id == "codex").unwrap();
        assert_eq!(low.foot, "");
        assert_eq!(low.note, "快用完");
        lock(&world.says).insert(CODEX, Ok(with_card(24.0, &[("x", DAY)])));
        click(&hub, "again");

        // A small one that is pressed is large until the panel closes.
        hub.event(&Event::RowClicked {
            list: "dials".into(),
            row: "agy".into(),
        });
        assert_eq!(cards(&settled(&hub)).0, ["agy", "codex", "agy-2"]);
        hub.close();
        hub.open();
        assert_eq!(cards(&settled(&hub)).0, large);

        // With none that asks for anything the program's own has the ring, and no name before half is gone.
        lock(&world.says).insert(SECOND, of("namewong", 64.0, 3 * DAY));
        lock(&world.says).insert(agy(3), of("studio", 55.0, 2 * DAY));
        let calm = click(&hub, "again");
        let front = &calm.gauges[2];
        assert_eq!((front.badge.as_str(), front.halo), ("", None));
        assert_eq!(front.card.as_ref().unwrap().subtitle, "yohane@example.com");
        lock(&world.says).insert(ANTIGRAVITY, of("yohane", 50.0, 5 * DAY));
        assert_eq!(click(&hub, "again").gauges[2].badge, "Yo");
    }

    #[test]
    fn no_more_accounts_are_asked_than_there_are_rings() {
        let folder = Folder::new();
        let agy = |number| Account {
            service: Service::Antigravity,
            number,
        };
        let any = || Ok(said("", vec![week(50.0)]));
        let world = world(&[(CLAUDE, any()), (ANTIGRAVITY, any())]);
        lock(&world.says).extend((2..=5).map(|n| (agy(n), any())));
        let kept = r#"{"off":["grok"],"added":["agy-2","agy-3","agy-4","agy-5"]}"#;
        std::fs::write(folder.0.join("kept.json"), kept).unwrap();
        let hub = hub(&folder, &world);
        hub.open();
        assert_eq!(settled(&hub).gauges.len(), 5);
        let five = [CLAUDE, ANTIGRAVITY, SECOND, agy(3), agy(4)];
        assert_eq!(asked(&world), five);
        let store = Store::new(folder.0.clone());
        assert_eq!(store.read().unwrap().off, [GROK, agy(5)].into());
        switch(&hub, "agy-5", true);
        assert_eq!(asked(&world), [], "there is no room");

        // Two programs are installed later: the one that is off can be switched on, and none pushes out what is seen.
        lock(&world.says).extend([(CODEX, any()), (GROK, any())]);
        click(&hub, "again");
        assert_eq!(asked(&world), five);
        assert!(store.read().unwrap().off.contains(&CODEX));
        switch(&hub, "agy-4", false);
        assert_eq!(switch(&hub, "grok", true).gauges.len(), 5);
        assert_eq!(asked(&world), [GROK]);

        // One is taken from the computer, its place is given away, and it is back: what is seen stays.
        let gone = lock(&world.says).remove(&CLAUDE).unwrap();
        click(&hub, "again");
        assert_eq!(switch(&hub, "agy-5", true).gauges.len(), 5);
        lock(&world.says).insert(CLAUDE, gone);
        asked(&world);
        click(&hub, "again");
        let five = [GROK, ANTIGRAVITY, SECOND, agy(3), agy(5)];
        assert_eq!(asked(&world), five);
        let off = [CLAUDE, CODEX, agy(4)];
        assert_eq!(store.read().unwrap().off, off.into());
    }

    #[test]
    fn accounts_are_kept_or_not_as_the_person_is_told() {
        let folder = Folder::new();
        let one = said("one@example.com", vec![week(87.0)]);
        let two = said("two@example.com", vec![week(42.0)]);
        let world = world(&[(ANTIGRAVITY, Ok(one)), (SECOND, Ok(two))]);
        let hub = hub(&folder, &world);
        let store = Store::new(folder.0.clone());
        let blocked = folder.0.join("kept.json.new");
        hub.open();
        settled(&hub);
        let add = || {
            let id = "new.agy".into();
            hub.event(&Event::Clicked { id });
        };
        // It is given up while the program is asked who it is.
        add();
        std::fs::create_dir_all(store.of(SECOND)).unwrap();
        assert!(store.read().unwrap().unwanted.contains(&SECOND));
        let held = lock(&world.says);
        *lock(&world.signs) = Some(Ok(()));
        let deadline = Instant::now() + Duration::from_secs(20);
        while lock(&world.signs).is_some() {
            assert!(Instant::now() < deadline, "sign-in never started");
            std::thread::sleep(Duration::from_millis(2));
        }
        hub.event(&Event::Clicked { id: "stop".into() });
        drop(held);
        assert_eq!(settled(&hub).text("note"), "已取消登录");
        assert!(!store.of(SECOND).exists());
        assert_eq!(store.read().unwrap().unwanted, [].into());

        // Nothing can be kept, before and after.
        std::fs::create_dir(&blocked).unwrap();
        add();
        let not = settled(&hub);
        assert_eq!(not.text("note"), "设置保存不了，暂时不能添加账号");
        std::fs::remove_dir(&blocked).unwrap();
        add();
        std::fs::create_dir_all(store.of(SECOND)).unwrap();
        std::fs::create_dir(&blocked).unwrap();
        *lock(&world.signs) = Some(Ok(()));
        let not = settled(&hub);
        assert_eq!(not.text("note"), "设置保存不了，没有添加这个账号");
        assert!(!not.has("words.agy-2") && !store.of(SECOND).exists());
        std::fs::remove_dir(&blocked).unwrap();

        // Nor when it is taken away: it stays.
        add();
        std::fs::create_dir_all(store.of(SECOND)).unwrap();
        *lock(&world.signs) = Some(Ok(()));
        assert!(settled(&hub).has("words.agy-2"));
        std::fs::create_dir(&blocked).unwrap();
        click(&hub, "remove.agy-2");
        let not = click(&hub, "remove.agy-2");
        assert_eq!(not.text("note"), "设置保存不了，没有移除");
        assert!(not.has("words.agy-2") && store.of(SECOND).exists());
        std::fs::remove_dir(&blocked).unwrap();

        // A file of it is in use: it goes the next time.
        let file = store.of(SECOND).join("in use");
        let open = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(file)
            .unwrap();
        click(&hub, "remove.agy-2");
        let later = click(&hub, "remove.agy-2");
        let note = "已移除，但有登录文件暂时删不掉，之后会再试";
        assert_eq!(later.text("note"), note);
        assert!(!later.has("words.agy-2") && store.of(SECOND).exists());
        drop(open);
        hub.look(false);
        settled(&hub);
        assert!(!store.of(SECOND).exists());
    }

    #[test]
    fn there_is_an_end_to_adding_accounts() {
        let folder = Folder::new();
        let world = world(&[(ANTIGRAVITY, Ok(said("", vec![week(50.0)])))]);
        let kept = |added: u8| Kept {
            added: (2..=u8::MAX)
                .take(added.into())
                .map(|number| Account {
                    service: Service::Antigravity,
                    number,
                })
                .collect(),
            ..Kept::default()
        };
        let any = || Ok(said("", vec![week(50.0)]));
        let all = kept(u8::MAX - 1).added;
        lock(&world.says).extend(all.into_iter().map(|a| (a, any())));
        let store = Store::new(folder.0.clone());
        let more = |added: u8| {
            assert!(store.write(&kept(added)));
            let hub = hub(&folder, &world);
            hub.open();
            settled(&hub);
            // Each page is checked as FinalTools does.
            let edit = click(&hub, "edit");
            hub.event(&Event::Clicked {
                id: "new.agy".into(),
            });
            let signing = hub.state().signing.is_some();
            click(&hub, "stop");
            assert_eq!(edit.has("add"), signing);
            signing
        };
        assert!(more(MOST as u8 - 1));
        assert!(!more(MOST as u8));
        assert!(!more(u8::MAX - 1));
    }

    #[test]
    fn an_account_is_added_and_taken_away() {
        let folder = Folder::new();
        let one = said("one@example.com", vec![week(87.0)]);
        let world = world(&[(ANTIGRAVITY, Ok(one.clone())), (SECOND, Ok(one))]);
        let hub = hub(&folder, &world);
        let store = Store::new(folder.0.clone());
        hub.open();
        settled(&hub);
        let sign = |signs| {
            // As the program does.
            std::fs::create_dir_all(store.of(SECOND)).unwrap();
            *lock(&world.signs) = signs;
        };
        let more = click(&hub, "add");
        assert!(more.has("new.agy") && !more.has("new.codex"));

        // The same account again, one that did not come to an end, and one that is given up.
        let add = || {
            hub.event(&Event::Clicked {
                id: "new.agy".into(),
            });
        };
        add();
        sign(Some(Ok(())));
        let twice = settled(&hub);
        assert_eq!(
            twice.text("note"),
            "one@example.com 已经在列表里了，请换一个账号登录"
        );
        assert!(!store.of(SECOND).exists() && !twice.has("words.agy-2"));
        add();
        sign(Some(Err(Failure::Unknown)));
        assert_eq!(settled(&hub).text("note"), "Antigravity 没有登录成功");
        add();
        let signing = seen();
        assert!(signing.has("stop") && !signing.has("add"));
        assert_eq!(click(&hub, "stop").text("note"), "已取消登录");

        // The browser comes forward, which closes the panel.
        lock(&world.says).insert(SECOND, Ok(said("two@example.com", vec![week(42.0)])));
        add();
        hub.close();
        hub.open();
        assert!(!seen().has("add"), "one at a time");
        hub.close();
        sign(Some(Ok(())));
        let added = settled(&hub);
        assert_eq!(added.notes, ["已添加 two@example.com"]);
        assert_eq!(
            (added.gauges.len(), added.gauges[1].badge.as_str()),
            (2, "Tw")
        );
        assert!(store.of(SECOND).exists());
        assert!(store.read().unwrap().added.contains(&SECOND));

        // It is signed out some day, and in again.
        lock(&world.says).insert(SECOND, Err(Failure::SignedOut));
        hub.open();
        let out = click(&hub, "again");
        assert_eq!(out.dials()[1].buttons[0].label, "重新登录");
        press(&hub, SECOND, "sign");
        lock(&world.says).insert(SECOND, Ok(said("two@example.com", vec![week(42.0)])));
        sign(Some(Ok(())));
        assert_eq!(settled(&hub).gauges[1].rings.len(), 1);

        // Two presses in a row take it away, and nothing else does.
        click(&hub, "edit");
        click(&hub, "remove.agy-2");
        click(&hub, "less");
        assert_eq!(click(&hub, "remove.agy-2").gauges.len(), 2);
        assert_eq!(click(&hub, "remove.agy-2").gauges.len(), 1);
        click(&hub, "remove.agy");
        click(&hub, "remove.agy");
        assert!(!store.of(SECOND).exists());
        let kept = store.read().unwrap();
        assert!(kept.added.is_empty() && kept.said.contains_key(&ANTIGRAVITY));

        // A sign-in that nobody finished is gone with the next process, and a folder of nobody knows what stays.
        sign(None);
        self::hub(&folder, &world);
        assert!(store.of(SECOND).exists());
        store.write(&Kept {
            unwanted: [SECOND].into(),
            ..kept
        });
        self::hub(&folder, &world);
        assert!(!store.of(SECOND).exists());
    }

    /// OpenCode's, which no program is asked about: with a key, and with three limits.
    #[test]
    fn an_account_with_a_key_is_added_and_has_three_rings() {
        const OPENCODE: Account = Account {
            service: Service::OpenCode,
            number: 2,
        };
        let all = |month| {
            vec![
                Limit::new(300, 88.0, Some(NOW + 3 * 3_600)),
                Limit::new(WEEK, 60.0, Some(NOW + 5 * DAY)),
                Limit::new(43_200, month, Some(NOW + 9 * DAY)),
            ]
        };
        let folder = Folder::new();
        let world = world(&[
            (CLAUDE, Ok(said("a@example.com", vec![week(64.0)]))),
            (OPENCODE, Err(Failure::SignedOut)),
        ]);
        let hub = stacked(&folder, &world);
        let store = Store::new(folder.0.clone());
        hub.open();
        assert_eq!(settled(&hub).gauges.len(), 1, "it is not there by itself");
        let typed = |value: &str| {
            hub.event(&Event::Changed {
                id: "key".into(),
                value: value.into(),
            });
            let seen = seen();
            let enter = seen.tree.as_ref().unwrap().find("enter").unwrap();
            matches!(enter.kind, Kind::Button { enabled: true, .. })
        };
        click(&hub, "edit");
        click(&hub, "add");
        let page = click(&hub, "new.opencode");
        let field = page.tree.as_ref().unwrap().find("key").unwrap();
        assert!(matches!(field.kind, Kind::TextField { masked: true, .. }));
        assert_eq!(
            [typed(" "), typed("a b"), typed("sk-1")],
            [false, false, true]
        );
        // It is still there after the page that has the key took the panel away, and not after a look at something else.
        click(&hub, "keys");
        assert_eq!(*lock(&world.browsed), [KEYS]);
        hub.close();
        hub.open();
        assert!(settled(&hub).has("key") && !hub.state().has_key());
        hub.close();
        hub.open();
        assert!(!settled(&hub).has("key"));

        // One that is refused leaves nothing.
        let add = |key: &str| {
            click(&hub, "new.opencode");
            hub.event(&Event::Submitted {
                id: "key".into(),
                value: key.into(),
            });
            settled(&hub)
        };
        let refused = add("sk-1 ");
        let note = "OpenCode 的密钥不能用，或没有 Go 订阅";
        assert_eq!(refused.text("note"), note);
        assert!(hub.state().kept.added.is_empty());
        lock(&world.says).insert(OPENCODE, Ok(said("", all(29.0))));
        let added = add("sk-2");
        assert_eq!(added.text("note"), "已添加 OpenCode");
        assert_eq!(added.text("whose.opencode-2"), "用你贴上的密钥查询");
        let keys = [(OPENCODE, "sk-1".into()), (OPENCODE, "sk-2".into())];
        assert_eq!(*lock(&world.keys), keys);
        assert!(hub.state().typed.is_empty());
        let gauge = &added.gauges[1];
        let rings: Vec<_> = gauge.rings.iter().map(|r| r.value).collect();
        assert_eq!(rings, [29, 60, 88], "the month outside");
        let words = "OpenCode 本月剩 29%，本周剩 60%，5 小时剩 88% · 距重置5天";
        assert_eq!(gauge.text, words);
        assert!(gauge.card.as_ref().unwrap().fits());

        // The week is the number.
        let page = click(&hub, "done");
        let dial = &page.dials()[1];
        let number = [&*dial.value, &*dial.label];
        assert_eq!(number, ["60", "本周剩余"]);
        assert_eq!(lines(dial), ["本月 29%", "5 小时 88%"]);
        assert_eq!((dial.rings.len(), dial.foot.as_str()), (3, ""));
        assert_eq!(dial.note, "距重置5天\n比匀速多用11%");
        // Beside a long address there is less room.
        let long = said("somebody.with.a.name@example.com", vec![week(64.0)]);
        lock(&world.says).insert(CLAUDE, Ok(long));
        assert_eq!(click(&hub, "again").dials()[1].note, "距重置5天");
        lock(&world.says).insert(OPENCODE, Ok(said("", all(9.0))));
        let low = click(&hub, "again");
        assert_eq!(low.dials()[1].foot, "本月快用完");
        assert_eq!(low.gauges[1].halo, Some(Level::Error));

        // A FinalTools with room for two shows the two that end first.
        let kept = store.read().unwrap();
        assert!(kept.added.contains(&OPENCODE));
        let old = self::hub(&folder, &world);
        let rings: Vec<_> = settled(&old).gauges[1]
            .rings
            .iter()
            .map(|r| r.value)
            .collect();
        assert_eq!(rings, [60, 88]);

        // The key is taken back some day.
        lock(&world.says).insert(OPENCODE, Err(Failure::SignedOut));
        let out = click(&hub, "again");
        let dial = &out.dials()[1];
        let words = [&*dial.label, &*dial.buttons[0].label];
        assert_eq!(words, ["密钥不能用", "换一个密钥"]);
        press(&hub, OPENCODE, "sign");
        lock(&world.says).insert(OPENCODE, Ok(said("", all(29.0))));
        assert!(typed("sk-3"));
        assert_eq!(click(&hub, "enter").text("note"), "已重新登录 OpenCode");
        // In the input box it is one only where a key is asked for.
        let text = String::from("sk-4");
        hub.event(&Event::Entered { text: text.clone() });
        assert_eq!(lock(&world.keys).len(), 3);
        let third = Account {
            number: 3,
            ..OPENCODE
        };
        lock(&world.says).insert(third, Err(Failure::Silent));
        click(&hub, "new.opencode");
        hub.event(&Event::Entered { text });
        settled(&hub);
        assert_eq!(lock(&world.keys)[3], (third, "sk-4".into()));
        assert_eq!(lock(&world.keys)[2], (OPENCODE, "sk-3".into()));
    }

    /// Gemini's, with Google's own page in the panel.
    #[test]
    fn an_account_is_signed_in_to_in_the_panel() {
        const GEMINI: Account = Account {
            service: Service::Gemini,
            number: 2,
        };
        let folder = Folder::new();
        let world = world(&[
            (CLAUDE, Ok(said("a@example.com", vec![week(64.0)]))),
            (ANTIGRAVITY, Ok(said("a@example.com", vec![week(50.0)]))),
            (GEMINI, Ok(said("a@example.com", vec![week(72.0)]))),
        ]);
        let hub = stacked(&folder, &world);
        hub.open();
        assert_eq!(settled(&hub).gauges.len(), 2, "it is not there by itself");
        *lock(&world.page) = Some(Page {
            window: 7,
            height: 560,
        });
        let page = || {
            let by = Instant::now() + Duration::from_secs(20);
            while hub.state().signing.as_ref().unwrap().page.is_none() {
                assert!(Instant::now() < by);
                std::thread::sleep(Duration::from_millis(2));
            }
            hub.draw();
            let kind = seen().tree.unwrap().root.kind;
            let window = matches!(
                kind,
                Kind::Window {
                    window: 7,
                    height: 560,
                    back: true,
                    ..
                }
            );
            assert!(window, "{kind:?}");
        };
        let add = || {
            hub.event(&Event::Clicked {
                id: "new.gemini".into(),
            });
            page();
        };
        assert!(click(&hub, "add").has("new.gemini"));
        add();
        let key = "escape".into();
        hub.event(&Event::Key {
            key,
            ctrl: false,
            alt: false,
            shift: false,
            win: false,
            held: false,
        });
        assert_eq!(settled(&hub).text("note"), "已取消登录");
        // It is there again after something else took the panel away.
        add();
        hub.close();
        hub.open();
        page();
        *lock(&world.signs) = Some(Ok(()));
        let added = settled(&hub);
        // The same address with another service is another account.
        assert_eq!(added.text("note"), "已添加 a@example.com");
        let words = "Gemini 本周剩 72% · a@example.com";
        assert_eq!(added.words()[1], words, "before Antigravity's");

        // It is over some day, and there is no such browser any more.
        lock(&world.says).insert(GEMINI, Err(Failure::SignedOut));
        click(&hub, "done");
        let out = click(&hub, "again");
        let dial = &out.dials()[1];
        let words = [&*dial.label, &*dial.buttons[0].label];
        assert_eq!(words, ["登录过期了", "重新登录"]);
        *lock(&world.page) = None;
        press(&hub, GEMINI, "sign");
        *lock(&world.signs) = Some(Err(Failure::Missing));
        let note = settled(&hub).text("note").to_string();
        assert!(note.contains("WebView2"), "{note}");
        // A FinalTools whose panel has no place for a window.
        hub.state().hosted = false;
        assert!(!click(&hub, "add").has("new.gemini"));
    }

    /// Six services with a ring each: one from before six ends the plug-in that sends as many.
    #[test]
    fn a_ring_for_each_service_where_there_is_room() {
        let folder = Folder::new();
        let any = || Ok(said("", vec![week(50.0)]));
        let opencode = Account {
            service: Service::OpenCode,
            number: 2,
        };
        let gemini = Account {
            service: Service::Gemini,
            number: 2,
        };
        let all = [CLAUDE, CODEX, GROK, gemini, ANTIGRAVITY, opencode];
        let world = world(&all.map(|a| (a, any())));
        let kept = r#"{"added":["opencode-2","gemini-2"]}"#;
        std::fs::write(folder.0.join("kept.json"), kept).unwrap();
        let hub = stacked(&folder, &world);
        assert_eq!(settled(&hub).gauges.len(), all.len());
        hub.state().six = false;
        hub.open();
        assert_eq!(settled(&hub).gauges.len(), GAUGES);
    }

    /// What the panel, the rings and the settings say, whatever it is about.
    #[test]
    fn all_of_it_is_in_english_too() {
        const KEYED: Account = Account {
            service: Service::OpenCode,
            number: 2,
        };
        let folder = Folder::new();
        let both = |left| {
            let five = Limit::new(300, left, Some(NOW + 3_600));
            vec![five, Limit::new(WEEK, 61.0, Some(NOW + 5 * DAY))]
        };
        let many = Said {
            limits: both(18.0),
            ..with_card(24.0, &[("a", DAY), ("b", 9 * DAY)])
        };
        let world = world(&[
            (CLAUDE, Ok(said("c@example.com", both(50.0)))),
            (CODEX, Ok(many)),
            (GROK, Err(Failure::Silent)),
            (ANTIGRAVITY, Err(Failure::SignedOut)),
            (SECOND, Err(Failure::Unknown)),
            (KEYED, Err(Failure::SignedOut)),
        ]);
        let kept = r#"{"added":["agy-2","opencode-2"]}"#;
        std::fs::write(folder.0.join("kept.json"), kept).unwrap();
        let english = |what: &dyn std::fmt::Debug| {
            let all = format!("{what:?}");
            assert!(!lang::has_chinese(&all), "{all}");
        };
        // The panel in Chinese is open as the language changes.
        let hub = stacked(&folder, &world);
        hub.open();
        settled(&hub);
        lang::with(lang::Lang::En, || {
            let look = || {
                hub.draw();
                let seen = seen();
                english(&seen.gauges);
                english(&seen.tree);
                let state = hub.state();
                let clock = |unix| hub.world.local(unix);
                english(&settings::page(&state, hub.world.now(), false, &clock));
                drop(state);
                seen
            };
            let now = look();
            let codex = &now.gauges[1];
            let words = "ChatGPT: weekly 61%, 5-hour 18% left · Reset credit: 24 hours";
            assert!(codex.text.starts_with(words), "{}", codex.text);
            let card = codex.card.as_ref().unwrap();
            let line = &card.lines[0];
            assert_eq!(
                [&*line.left, &line.right, &line.note],
                ["Weekly", "61% left", "Resets in 5 days · 10% over pace"]
            );
            assert_eq!(card.foot, "Reset credit: 24 hours left");
            let button = now.dials().iter().find_map(|d| d.buttons.first());
            assert!(button.unwrap().label.starts_with("Reset ×2"));

            for stacks in [false, true] {
                let mut state = hub.state();
                (state.stacks, state.settings) = (stacks, !stacks);
                state.hosted = true;
                drop(state);
                for view in [
                    View::Dials,
                    View::Edit { more: false },
                    View::Edit { more: true },
                    View::Remind,
                    View::Key {
                        account: None,
                        away: false,
                    },
                    View::Key {
                        account: Some(KEYED),
                        away: false,
                    },
                ] {
                    hub.state().view = view;
                    look();
                }
            }
            hub.state().view = View::Dials;
            press(&hub, CODEX, "card");
            let asks = look();
            assert_eq!(asks.dials()[0].title, "Use 1 Reset Credit?");
            assert_eq!(
                lines(&asks.dials()[0]),
                [
                    "Weekly limit 61% → 100%",
                    "Reset credits 2 → 1",
                    "This one expires Tomorrow 12:00"
                ]
            );
            let outcomes = [
                Outcome::Reset,
                Outcome::Already,
                Outcome::Nothing,
                Outcome::NoCard,
                Outcome::Gone,
                Outcome::Elsewhere,
                Outcome::Unsent,
                Outcome::Unsure,
            ];
            for outcome in outcomes.map(Some).into_iter().chain([None]) {
                if let View::Card(using) = &mut hub.state().view {
                    (using.asked, using.outcome) = (true, outcome);
                }
                look();
            }
            for service in [
                Service::Antigravity,
                Service::ChatGpt,
                Service::Gemini,
                Service::OpenCode,
            ] {
                for (passed, stopped) in [(false, false), (true, false), (false, true)] {
                    let mut state = hub.state();
                    state.view = View::Edit { more: false };
                    state.signing = Some(Signing {
                        account: Account { service, number: 3 },
                        page: None,
                        passed,
                        stop: Arc::new(AtomicBool::new(stopped)),
                    });
                    drop(state);
                    look();
                }
            }
            hub.state().signing = None;

            // What goes wrong, and what came of a sign-in.
            let wrong = hub.set("key", &Value::Text("no key".into()));
            english(&wrong.unwrap_err());
            let signed = |said: Result<Said, Failure>, stopped| {
                hub.signed_in(SECOND, said, &AtomicBool::new(stopped));
                english(&seen().notes);
                english(&hub.state().note.as_ref().unwrap().words());
                look();
            };
            let month = vec![Limit::new(43_200, 3.0, None), week(61.0)];
            signed(Ok(said("b@example.com", month)), false);
            let note = hub.state().note.clone().unwrap();
            assert_eq!(note.words(), "Signed in again as b@example.com");
            signed(Err(Failure::Silent), true);
            signed(Err(Failure::Silent), false);
            hub.state().stacks = false;
            let cards = look().gauges.into_iter().filter_map(|g| g.card);
            let low = cards.into_iter().find(|c| c.subtitle == "b@example.com");
            assert_eq!(low.unwrap().foot, "Near monthly limit");
            world.now.store(NOW + 3_000, Ordering::Relaxed);
            look();
            hub.state().unread = true;
            look();
            let none = State::default();
            let clock = |unix| hub.world.local(unix);
            english(&draw::panel(&none, NOW, false, &clock));
            english(&settings::page(&none, NOW, false, &clock));
        });
    }

    /// FinalTools cuts a line off where the card ends. The narrowest are five side by side; one alone is the widest.
    #[test]
    fn the_english_fits_on_the_cards() {
        let folder = Folder::new();
        let unused = Limit::new(WEEK, 90.0, Some(NOW + 23 * 3_600 + 59 * 60));
        let low = vec![Limit::new(43_200, 3.0, None), week(61.0)];
        let world = world(&[
            (CLAUDE, Err(Failure::SignedOut)),
            (CODEX, Ok(with_card(61.0, &[("one", 20 * 3_600)]))),
            (GROK, Ok(said("", vec![unused]))),
            (ANTIGRAVITY, Ok(said("a@example.com", low))),
        ]);
        let hub = hub(&folder, &world);
        hub.open();
        settled(&hub);
        let clock = |unix| hub.world.local(unix);
        let fits = |now| {
            let seen = Seen {
                tree: Some(draw::panel(&hub.state(), now, false, &clock)),
                ..Seen::default()
            };
            for dial in seen.dials() {
                let few = |text: &str, most: usize| {
                    for line in text.split('\n') {
                        assert!(line.chars().count() <= most, "{line:?}");
                    }
                };
                few(&dial.label, 19);
                few(&dial.note, 20);
                few(&dial.foot, 18);
                dial.buttons.iter().for_each(|b| few(&b.label, 13));
            }
            format!("{:?}", seen.tree)
        };
        lang::with(lang::Lang::En, || {
            let all = fits(NOW);
            for words in [
                "a terminal, sign in,",
                "Reset ×1",
                "Plenty left to use",
                "Near monthly limit",
            ] {
                assert!(all.contains(words), "{words}: {all}");
            }
            assert!(fits(NOW + DAY).contains("As of yesterday"));
            let unknown = Some(Failure::Unknown);
            hub.state().now.get_mut(&CLAUDE).unwrap().failure = unknown;
            assert!(fits(NOW).contains("it’s up to date"));

            press(&hub, CODEX, "card");
            for outcome in [None, Some(Outcome::Unsure), Some(Outcome::Unsent)] {
                if let View::Card(using) = &mut hub.state().view {
                    using.outcome = outcome;
                }
                hub.draw();
                let note = seen().dials()[0].note.clone();
                assert!(!note.is_empty());
                assert!(note.split('\n').all(|l| l.chars().count() <= 54), "{note}");
            }
        });
    }

    /// The panel and the settings say what came of it in the language there is then.
    #[test]
    fn what_was_said_follows_the_language() {
        use lang::Lang;
        let folder = Folder::new();
        let world = world(&[(ANTIGRAVITY, Ok(said("a@example.com", vec![week(50.0)])))]);
        let hub = stacked(&folder, &world);
        hub.open();
        settled(&hub);
        click(&hub, "edit");
        let both = || {
            [Lang::Zh, Lang::En].map(|lang| {
                lang::with(lang, || {
                    hub.language();
                    let words = seen().text("note").to_string();
                    let state = hub.state();
                    if let Some(signed) = &state.signed {
                        assert_eq!(signed.note.words(), words);
                        let clock = |unix| hub.world.local(unix);
                        let page = settings::page(&state, NOW, false, &clock);
                        assert!(format!("{page:?}").contains(&words), "{words}");
                    }
                    words
                })
            })
        };
        let signed = |account: Account, said: Result<Said, Failure>, stopped| {
            hub.signed_in(account, said, &AtomicBool::new(stopped));
            both()
        };
        let whose = |mail| Ok(said(mail, vec![week(61.0)]));
        let key = Account {
            service: Service::OpenCode,
            number: 2,
        };
        for (is, zh, en) in [
            (
                signed(SECOND, Err(Failure::Silent), true),
                "已取消登录",
                "Sign-in canceled",
            ),
            (
                signed(SECOND, Err(Failure::Silent), false),
                "Antigravity 没有登录成功",
                "Couldn’t sign in to Antigravity",
            ),
            (
                signed(key, Err(Failure::SignedOut), false),
                "OpenCode 的密钥不能用，或没有 Go 订阅",
                "OpenCode key doesn’t work, or has no Go subscription",
            ),
            (
                signed(SECOND, whose("a@example.com"), false),
                "a@example.com 已经在列表里了，请换一个账号登录",
                "a@example.com is already in the list. Sign in with a different account",
            ),
            (
                signed(SECOND, whose("b@example.com"), false),
                "已添加 b@example.com",
                "Added b@example.com",
            ),
            (
                signed(SECOND, whose("b@example.com"), false),
                "已重新登录 b@example.com",
                "Signed in again as b@example.com",
            ),
            (
                signed(SECOND, whose(""), false),
                "已重新登录 Antigravity",
                "Signed in to Antigravity again",
            ),
            (
                signed(SECOND, whose("b@example.com"), true),
                "取消前已完成登录，额度已更新",
                "Sign-in finished before it was canceled. Usage is up to date",
            ),
        ] {
            assert_eq!(is, [zh, en]);
        }

        // Nothing can be kept.
        hub.state().signed = None;
        let blocked = folder.0.join("kept.json.new");
        std::fs::create_dir(&blocked).unwrap();
        click(&hub, "new.agy");
        assert_eq!(both(), NOT_NOW.both());
        click(&hub, "remove.agy-2");
        click(&hub, "remove.agy-2");
        assert_eq!(both(), NOT_REMOVED.both());
    }

    #[test]
    fn a_key_is_a_uuid_and_another_each_time() {
        let (one, two) = (key(), key());
        assert_ne!(one, two);
        let parts: Vec<_> = one.split('-').map(str::len).collect();
        assert_eq!(parts, [8, 4, 4, 4, 12]);
        assert_eq!(&one[14..15], "4");
        assert!("89ab".contains(&one[19..20]), "{one}");
    }

    /// For the store (`tools/shots.ps1`): plans that are nobody's.
    #[test]
    #[ignore = "writes the panel for the store's pictures"]
    fn store_shots() {
        let Some(mut shots) = ft_plugin_run::shots::Shots::of("aiquota") else {
            return;
        };
        let folder = Folder::new();
        let limit =
            |minutes, left, hours: u64| Limit::new(minutes, left, Some(NOW + hours * 3_600));
        let card = |hours: u64| Card {
            id: Some("card".into()),
            expires: Some(NOW + hours * 3_600),
        };
        let (short, long) = (300, WEEK);
        let claude = said(
            "demo.a@example.com",
            vec![limit(short, 82.0, 3), limit(long, 64.0, 164)],
        );
        let codex = Said {
            cards: vec![card(20)],
            ..said("demo.b@example.com", vec![limit(long, 24.0, 50)])
        };
        let first = said(
            "demo.a@example.com",
            vec![limit(short, 100.0, 5), limit(long, 87.0, 122)],
        );
        let second = said(
            "demo.c@example.com",
            vec![limit(short, 18.0, 2), limit(long, 42.0, 74)],
        );
        let world = world(&[
            (CLAUDE, Ok(claude)),
            (CODEX, Ok(codex)),
            (GROK, Ok(said("", vec![limit(long, 76.0, 74)]))),
            (ANTIGRAVITY, Ok(first)),
            (SECOND, Ok(second)),
        ]);
        let kept = r#"{"added":["agy-2"]}"#;
        std::fs::write(folder.0.join("kept.json"), kept).unwrap();
        let hub = hub(&folder, &world);
        let wanted = |m: &(FromPlugin, Vec<u8>)| {
            matches!(m.0, FromPlugin::Ui { .. } | FromPlugin::Picture { .. })
        };
        let mut shoot = |name: &str| {
            let by = Instant::now() + Duration::from_secs(20);
            while hub.state().now.values().any(|of| of.busy) {
                assert!(Instant::now() < by);
                std::thread::sleep(Duration::from_millis(2));
            }
            shots.take(sent().into_iter().filter(wanted));
            shots.save(name, "");
        };
        hub.open();
        shoot("panel");
        press(&hub, CODEX, "card");
        shoot("card");
        press(&hub, CODEX, "back");
        hub.event(&Event::Clicked { id: "edit".into() });
        shoot("edit");
        hub.event(&Event::Clicked {
            id: "remind".into(),
        });
        shoot("remind");
    }
}
