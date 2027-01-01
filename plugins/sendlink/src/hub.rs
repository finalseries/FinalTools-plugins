//! What there is and what happens to it: the ticket on the panel, the send that is on its way, the ones before, and the pass
//! they take. What takes time is on threads, which look the state up again when they are done.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::{AccountState, Gauge, Level, PassOutcome, RequestId, Ring};
use ft_plugin_guest::core::ui::Tree;
use ft_plugin_guest::Remote;
use lang::{tr, trf, Text};

use crate::desktop::Desktop;
use crate::files::{self, Found, Item};
use crate::job::{After, Job, Kept, Next, Task, Why};
use crate::kept;
use crate::panel::{self, Fixed};
use crate::site::{Limits, Listed, New, NewFile, No, Site};

/// Parts on their way at the same time.
const WORKERS: usize = 4;
/// A pass is not used in its last minute.
const SPARE: Duration = Duration::from_secs(60);
/// How often the panel hears how far it is, and the disk at most.
const TICK: Duration = Duration::from_millis(300);
const SAVE: Duration = Duration::from_secs(2);
const CLIPBOARD: Text = Text::new(
    "剪贴板正被占用，请再按一次",
    "The clipboard is in use. Try again.",
);
const ICON: &[u8] = include_bytes!("../gauge.png");

/// A credential: no `Debug`, and nowhere but in memory.
struct Pass {
    text: String,
    got: Instant,
    until: Instant,
}

/// What the site is to do once there is a pass.
#[derive(Clone)]
enum Want {
    List,
    Create(Order),
    Keep {
        id: String,
        days: u32,
    },
    /// `told`: the person sees what came of it.
    Remove {
        id: String,
        told: bool,
    },
}

/// A link that is asked for.
#[derive(Clone)]
struct Order {
    items: Vec<Item>,
    days: u32,
    password: Option<String>,
    max: Option<u32>,
    /// The person knows that the oldest may go for it.
    warned: bool,
}

/// What went wrong with a ticket.
#[derive(Clone, Debug)]
pub enum Said {
    /// FinalTools gave no pass.
    NoPass(PassOutcome),
    No(No),
    /// This file is not where it was.
    Missing(String),
    /// This one is not what it was when it was handed over.
    Other(String),
    /// Nor is this one, and a part of it was sent.
    OtherSince(String),
    /// The site has nothing of it any more.
    Cleared,
}

impl Said {
    pub fn words(&self, limits: Limits) -> String {
        match self {
            Said::NoPass(outcome) => no_pass(*outcome).into(),
            Said::No(no) => says(*no, limits),
            Said::Missing(name) => trf!(
                "找不到「{}」，它可能被移走了",
                "Couldn’t find “{}”. It may have been moved.",
                panel::called(name)
            ),
            Said::Other(name) => trf!(
                "「{}」刚被改过，再按一次就发现在的内容",
                "“{}” was just changed. Click again to send it as it is now.",
                panel::called(name)
            ),
            Said::OtherSince(name) => trf!(
                "「{}」在传的时候被改了，要重新生成链接",
                "“{}” changed while it was being sent. Create the link again.",
                panel::called(name)
            ),
            Said::Cleared => tr!(
                "之前传的已经被清掉了，要重新生成链接",
                "What was already sent is no longer there. Create the link again."
            )
            .into(),
        }
    }
}

/// The last link, until the person begins another.
pub struct Done {
    pub id: String,
    pub link: String,
    pub count: usize,
    pub bytes: u64,
    pub days: u32,
    pub copied: bool,
    /// It was on the panel.
    seen: bool,
}

pub struct State {
    pub remote: Remote,
    pub open: bool,
    /// None when this FinalTools lends no account.
    pub account: Option<AccountState>,
    /// The sign-in is from before it could be used for this.
    pub again: bool,
    pub files: Vec<Item>,
    pub next: Vec<Item>,
    pub days: u32,
    pub max: Option<u32>,
    pub password: String,
    /// The link is being asked for.
    pub making: bool,
    pub job: Option<Job>,
    /// The options of that job, for the panel: they are fixed.
    pub fixed: Option<Fixed>,
    pub done: Option<Done>,
    pub listed: Option<Listed>,
    /// Asked once more whether to call it off, or to delete this one.
    pub sure: bool,
    pub deleting: Option<String>,
    pub all: bool,
    /// What went wrong with this ticket.
    pub said: Option<Said>,
    /// It was not sent, since the oldest would have gone for it unsaid; the next time it is.
    pub room: bool,
    choosing: bool,
    pass: Option<Pass>,
    asked: Option<RequestId>,
    requests: u32,
    /// With whether another pass may still help, if it is refused.
    wants: Vec<(Want, bool)>,
    /// Another with every sign-in: what was asked for in the one before is not for this one.
    era: u64,
    serial: u64,
    drawn: Option<Tree>,
    gauge: Option<(u8, Level, String)>,
}

impl State {
    fn new(remote: Remote) -> State {
        State {
            remote,
            open: false,
            account: None,
            again: false,
            files: Vec::new(),
            next: Vec::new(),
            days: Limits::default().days,
            max: None,
            password: String::new(),
            making: false,
            job: None,
            fixed: None,
            done: None,
            listed: None,
            sure: false,
            deleting: None,
            all: false,
            said: None,
            room: false,
            choosing: false,
            pass: None,
            asked: None,
            requests: 0,
            wants: Vec::new(),
            era: 0,
            serial: 0,
            drawn: None,
            gauge: None,
        }
    }

    pub fn limits(&self) -> Limits {
        self.listed
            .as_ref()
            .map_or_else(Limits::default, |l| l.limits)
    }

    /// Whether the account can be used, as far as the panel knows.
    pub fn signed_in(&self) -> bool {
        matches!(self.account, Some(AccountState::Ready | AccountState::Ask)) && !self.again
    }

    fn pass(&self) -> Option<String> {
        let now = Instant::now();
        let good = self.pass.as_ref().filter(|p| p.until > now);
        good.map(|p| p.text.clone())
    }

    /// FinalTools asks the person if it has to and this is while handling what they did.
    fn ask_pass(&mut self) {
        if self.asked.is_none() {
            self.requests += 1;
            let request = RequestId(self.requests);
            self.asked = Some(request);
            self.remote.pass(request);
        }
    }

    /// The pass was refused. Unless there is another by now.
    fn drop_pass(&mut self, used: &str) {
        if self.pass.as_ref().is_some_and(|p| p.text == used) {
            self.pass = None;
        }
    }

    pub fn redraw(&mut self) {
        self.drawn = None;
    }

    fn warn(&self, text: &str) {
        self.remote.notify(text, Level::Warning);
    }

    fn draw(&mut self) {
        self.draw_gauge();
        if self.open {
            let tree = panel::tree(self);
            if self.drawn.as_ref() != Some(&tree) {
                self.remote.ui(tree.clone());
                self.drawn = Some(tree);
            }
        }
    }

    fn draw_gauge(&mut self) {
        let gauge = match (&self.job, &self.done) {
            (Some(job), _) => {
                let part = (job.part() * 100.0) as u8;
                let text = panel::headline(self, job);
                let held = job.why().is_some();
                Some((part, if held { Level::Warning } else { Level::Info }, text))
            }
            (None, Some(done)) if !done.seen => {
                let text = tr!("链接好了，点开复制", "Link ready. Open to copy it.");
                Some((100, Level::Info, text.into()))
            }
            _ => None,
        };
        if gauge != self.gauge {
            let shown = gauge.iter().map(|(value, level, text)| {
                let ring = Ring {
                    value: *value,
                    level: *level,
                    ..Ring::default()
                };
                let gauge = Gauge {
                    rings: vec![ring],
                    text: text.clone(),
                    ..Gauge::default()
                };
                (ICON, gauge)
            });
            self.remote.gauges(&shown.collect::<Vec<_>>());
            self.gauge = gauge;
        }
    }
}

pub struct Hub {
    state: Mutex<State>,
    turn: Condvar,
    site: Site,
    desktop: Arc<dyn Desktop>,
    folder: Mutex<PathBuf>,
}

impl Hub {
    pub fn new(site: Site, desktop: Arc<dyn Desktop>, remote: Remote) -> Hub {
        Hub {
            state: Mutex::new(State::new(remote)),
            turn: Condvar::new(),
            site,
            desktop,
            folder: Mutex::default(),
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn folder(&self) -> PathBuf {
        let folder = self.folder.lock().unwrap_or_else(PoisonError::into_inner);
        folder.clone()
    }

    fn aside(self: &Arc<Hub>, work: impl FnOnce(&Arc<Hub>) + Send + 'static) {
        let hub = self.clone();
        std::thread::spawn(move || work(&hub));
    }

    /// Changes the state, and the panel with it.
    pub fn change<T>(self: &Arc<Hub>, change: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.lock();
        let out = change(&mut state);
        state.draw();
        self.turn.notify_all();
        out
    }

    /// The same, unless the person signed out since `era`.
    fn still<T>(self: &Arc<Hub>, era: u64, change: impl FnOnce(&mut State) -> T) -> Option<T> {
        self.change(|state| (state.era == era).then(|| change(state)))
    }

    // What FinalTools says.

    /// The process runs: what was on its way goes on.
    pub fn started(self: &Arc<Hub>, remote: Remote, folder: PathBuf) {
        let going = kept::load(&folder);
        *self.folder.lock().unwrap_or_else(PoisonError::into_inner) = folder;
        self.change(|state| {
            state.remote = remote;
            if let Some(going) = going {
                self.begin(state, going, None);
            }
        });
    }

    pub fn opened(self: &Arc<Hub>, remote: Remote, account: Option<AccountState>) {
        self.change(|state| {
            state.remote = remote;
            state.open = true;
            state.drawn = None;
            (state.sure, state.all, state.deleting) = (false, false, None);
            if state.done.as_ref().is_some_and(|d| d.seen) {
                self.another(state);
            }
            if let Some(done) = &mut state.done {
                done.seen = true;
            }
            self.account(state, account);
        });
    }

    pub fn closed(self: &Arc<Hub>) {
        self.change(|state| {
            (state.open, state.said) = (false, None);
            if state.job.is_none() {
                state.password.clear();
            }
            if state.account != Some(AccountState::Ready) {
                // The question went with the panel.
                (state.asked, state.making) = (None, false);
                state.wants.clear();
            }
        });
    }

    pub fn account(self: &Arc<Hub>, state: &mut State, account: Option<AccountState>) {
        let was = std::mem::replace(&mut state.account, account);
        match account {
            Some(AccountState::Ready) => {
                // Another sign-in than the one that would not do.
                state.again &= was == account;
                if let Some(job) = &mut state.job {
                    job.has_pass();
                }
                if state.open {
                    self.want(state, Want::List);
                }
            }
            Some(AccountState::Ask) => {
                state.again &= was == account;
                state.pass = None;
            }
            Some(AccountState::Out | AccountState::Waiting) | None => {
                state.era += 1;
                (state.pass, state.asked, state.listed) = (None, None, None);
                (state.making, state.all, state.deleting) = (false, false, None);
                // The oldest of another account are others.
                state.room = false;
                state.wants.clear();
                if state.done.is_some() {
                    self.another(state);
                }
            }
        }
    }

    pub fn passed(
        self: &Arc<Hub>,
        state: &mut State,
        request: RequestId,
        outcome: PassOutcome,
        pass: &[u8],
    ) {
        if state.asked != Some(request) {
            return;
        }
        state.asked = None;
        let (now, open) = (Instant::now(), state.making || !state.wants.is_empty());
        let why = match outcome {
            PassOutcome::Granted { seconds } => {
                let good = Duration::from_secs(seconds.into()).saturating_sub(SPARE);
                state.pass = String::from_utf8(pass.to_vec()).ok().map(|text| Pass {
                    text,
                    got: now,
                    until: now + good,
                });
                if let Some(job) = &mut state.job {
                    job.has_pass();
                }
                if let Some(pass) = state.pass() {
                    let era = state.era;
                    for (want, first) in std::mem::take(&mut state.wants) {
                        let pass = pass.clone();
                        self.aside(move |hub| hub.carry_out(want, pass, first, era));
                    }
                }
                return;
            }
            PassOutcome::Declined | PassOutcome::Out | PassOutcome::Refused => Why::Pass,
            PassOutcome::Again => {
                state.again = true;
                Why::Pass
            }
            PassOutcome::Unavailable => Why::Site,
            PassOutcome::Unreachable => Why::Net,
        };
        if let Some(job) = &mut state.job {
            job.pause(why, now);
        }
        let wants = std::mem::take(&mut state.wants);
        state.making = false;
        if open && wants.iter().any(|(w, _)| matches!(w, Want::Create(_))) {
            self.anew(state, Said::NoPass(outcome));
        } else if wants
            .iter()
            .any(|(w, _)| matches!(w, Want::Keep { .. } | Want::Remove { told: true, .. }))
        {
            state.warn(no_pass(outcome));
        }
    }

    // What the site is asked for.

    fn want(self: &Arc<Hub>, state: &mut State, want: Want) {
        match state.pass() {
            Some(pass) => {
                let era = state.era;
                self.aside(move |hub| hub.carry_out(want, pass, true, era));
            }
            None => {
                state.wants.push((want, true));
                state.ask_pass();
            }
        }
    }

    /// `first`: with another pass it may still do.
    fn carry_out(self: &Arc<Hub>, want: Want, pass: String, first: bool, era: u64) {
        let failed = match &want {
            Want::List => self.site.list(&pass).map(|listed| {
                self.still(era, |state| state.listed = Some(listed));
            }),
            Want::Create(order) => self.create(order, &pass, era),
            Want::Keep { id, days } => self.site.keep(&pass, id, *days).map(|until| {
                self.still(era, |state| {
                    if let Some(done) = state.done.as_mut().filter(|d| d.id == *id) {
                        done.days = *days;
                    }
                    let said = panel::lasts(&until);
                    state.remote.notify(&said, Level::Info);
                    self.want(state, Want::List);
                });
            }),
            Want::Remove { id, told } => match self.site.remove(&pass, id) {
                // Gone already is as good.
                Ok(()) | Err(No::Gone) => {
                    self.still(era, |state| {
                        if let Some(listed) = &mut state.listed {
                            listed.sends.retain(|s| s.id != *id);
                        }
                        if *told {
                            let said = tr!(
                                "已删除，链接不能再用了",
                                "Deleted. The link no longer works."
                            );
                            state.remote.notify(said, Level::Info);
                        }
                        self.want(state, Want::List);
                    });
                    Ok(())
                }
                Err(no) => Err(no),
            },
        };
        let Err(no) = failed else { return };
        self.still(era, |state| {
            if no == No::Pass {
                state.drop_pass(&pass);
                if first {
                    state.wants.push((want, false));
                    state.ask_pass();
                    return;
                }
            }
            match want {
                Want::Create(_) => self.anew(state, Said::No(no)),
                Want::Keep { .. } | Want::Remove { told: true, .. } => {
                    state.warn(&says(no, state.limits()));
                }
                Want::List | Want::Remove { .. } => {}
            }
        });
    }

    /// Asks for the link, and begins to send. Not if something came out before that the person is to see first.
    fn create(self: &Arc<Hub>, order: &Order, pass: &str, era: u64) -> Result<(), No> {
        let mut items = Vec::new();
        for item in &order.items {
            let Some(now) = item.again() else {
                let said = Said::Missing(item.name.clone());
                self.still(era, |state| self.anew(state, said));
                return Ok(());
            };
            items.push(now);
        }
        // What they pressed for is what goes.
        let other = items.iter().zip(&order.items).find(|(now, was)| now != was);
        if let Some((other, _)) = other {
            let said = Said::Other(other.name.clone());
            self.still(era, |state| {
                (state.files, state.room) = (items, false);
                self.anew(state, said);
            });
            return Ok(());
        }
        let listed = self.site.list(pass)?;
        let goes = self.still(era, |state| {
            state.listed = Some(listed);
            state.files = items.clone();
            let unsaid = panel::no_room(state) && !order.warned;
            let goes = panel::too_much(state).is_none() && !unsaid;
            (state.making, state.room) = (goes, unsaid);
            if !goes && !state.open {
                state.warn(tr!(
                    "还没有发出去，打开「发链接」看看",
                    "Nothing was sent yet. Open Send Link to see why."
                ));
            }
            goes
        });
        if goes != Some(true) {
            return Ok(());
        }
        let file = |i: &Item| NewFile {
            name: i.name.clone(),
            bytes: i.bytes,
        };
        let new = New {
            title: files::title(&items),
            days: order.days,
            password: order.password.clone(),
            max_downloads: order.max,
            files: items.iter().map(file).collect(),
        };
        let made = self.site.create(pass, &new)?;
        let kept = Kept {
            id: made.id.clone(),
            link: self.site.link(&made.path),
            title: new.title.clone(),
            days: new.days,
            done: items.iter().map(|i| i.bytes == 0).collect(),
            items,
        };
        let begun = self.still(era, |state| {
            (state.making, state.room) = (false, false);
            state.files.clear();
            if !made.removed.is_empty() {
                let gone = trf!(
                    "为了腾出空间，删掉了最旧的：{}",
                    "To make room, your oldest links were deleted: {}",
                    made.removed.join(lang::comma())
                );
                let gone: String = gone.chars().take(200).collect();
                state.remote.notify(&gone, Level::Info);
            }
            self.begin(state, kept, Some(Fixed::of(&new)));
        });
        if begun.is_none() {
            // They signed out meanwhile. If this fails too, the site clears it up by itself.
            let _ = self.site.remove(pass, &made.id);
        }
        Ok(())
    }

    // The send on its way.

    fn begin(self: &Arc<Hub>, state: &mut State, kept: Kept, fixed: Option<Fixed>) {
        state.serial += 1;
        let serial = state.serial;
        let _ = kept::save(&self.folder(), &kept);
        state.job = Some(Job::new(kept, serial));
        (state.fixed, state.done, state.sure) = (fixed, None, false);
        for _ in 0..WORKERS {
            self.aside(move |hub| hub.work(serial));
        }
        self.aside(move |hub| hub.watch(serial));
    }

    /// One of the threads that send. Ends with the job.
    fn work(self: &Arc<Hub>, serial: u64) {
        let mut state = self.lock();
        loop {
            let now = Instant::now();
            let (pass, asked) = (state.pass(), state.asked.is_some());
            let Some(job) = state.job.as_mut().filter(|j| j.serial == serial) else {
                return;
            };
            let waits = match (job.waits(now), pass) {
                (Some(waits), _) => waits,
                (None, None) => {
                    if !asked {
                        state.ask_pass();
                    }
                    TICK
                }
                (None, Some(pass)) => match job.next() {
                    Next::Do(task) => {
                        let task = self.prepare(job, task);
                        drop(state);
                        self.carry(serial, task, &pass);
                        state = self.lock();
                        continue;
                    }
                    Next::Wait => Duration::from_secs(60),
                },
            };
            let woken = self.turn.wait_timeout(state, waits);
            state = woken.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    fn prepare(&self, job: &Job, task: Task) -> (String, Item, Task) {
        let (Task::Ask(n) | Task::Put(n, _)) = &task;
        (job.kept.id.clone(), job.kept.items[*n].clone(), task)
    }

    fn carry(self: &Arc<Hub>, serial: u64, (id, item, task): (String, Item, Task), pass: &str) {
        match task {
            Task::Ask(n) => {
                let parts = self.site.parts(pass, &id, n);
                self.of(serial, |state| {
                    let now = Instant::now();
                    if matches!(parts, Err(No::Pass)) {
                        let new = |p: &Pass| p.text == pass && p.got.elapsed() < SPARE;
                        let odd = state.pass.as_ref().is_some_and(new);
                        state.drop_pass(pass);
                        if let Some(job) = state.job.as_mut().filter(|_| odd) {
                            // Passes the site does not take: not one after another.
                            job.pause(Why::Site, now);
                        }
                    }
                    let job = state.job.as_mut()?;
                    Some(job.told(n, parts, now))
                });
            }
            Task::Put(n, part) => {
                let went = std::cell::Cell::new(0);
                let on = |bytes| {
                    went.set(went.get() + bytes);
                    let mut state = self.lock();
                    let job = state.job.as_mut().filter(|j| j.serial == serial);
                    job.map(|j| j.went(bytes)).is_some()
                };
                let done = item
                    .read(part.from, part.bytes)
                    .and_then(|bytes| self.site.put(&part.url, &bytes, &on));
                self.of(serial, |state| {
                    let job = state.job.as_mut()?;
                    Some(job.put(n, &part, went.get(), done, Instant::now()))
                });
            }
        }
    }

    /// What came of a task, unless its job is not there any more.
    fn of(self: &Arc<Hub>, serial: u64, change: impl FnOnce(&mut State) -> Option<After>) {
        let mut state = self.lock();
        if state.job.as_ref().is_none_or(|j| j.serial != serial) {
            return;
        }
        match change(&mut state) {
            Some(After::Ready) => self.ready(&mut state),
            Some(After::Gone) => {
                if let Some(job) = self.end(&mut state) {
                    state.files = job.kept.items;
                }
                self.anew(&mut state, Said::Cleared);
            }
            Some(After::Changed(name)) => {
                self.call_off(&mut state);
                self.anew(&mut state, Said::OtherSince(name));
                // Said, so the ticket is for what they are by now.
                self.aside(|hub| hub.look_again());
            }
            Some(After::GoesOn) | None => {}
        }
        self.turn.notify_all();
    }

    fn look_again(self: &Arc<Hub>) {
        let files = self.lock().files.clone();
        let now: Vec<_> = files.iter().filter_map(Item::again).collect();
        self.change(|state| {
            for item in &mut state.files {
                if let Some(now) = now.iter().find(|n| n.path == item.path) {
                    *item = now.clone();
                }
            }
        });
    }

    /// The files are on the ticket again, and this is why.
    fn anew(&self, state: &mut State, said: Said) {
        state.making = false;
        if !state.open {
            state.warn(&said.words(state.limits()));
        }
        state.said = Some(said);
        state.draw();
    }

    /// Nothing more is done for the job, which is not kept any longer.
    fn end(&self, state: &mut State) -> Option<Job> {
        kept::forget(&self.folder());
        state.sure = false;
        state.job.take()
    }

    fn ready(self: &Arc<Hub>, state: &mut State) {
        let Some(job) = self.end(state) else { return };
        let (count, bytes) = (job.kept.items.len(), job.total());
        let Kept { id, link, days, .. } = job.kept;
        state.password.clear();
        state.done = Some(Done {
            id,
            link,
            count,
            bytes,
            days,
            copied: false,
            seen: state.open,
        });
        if state.open {
            self.copy_done(state);
        } else {
            // The clipboard is the person's as long as they are at something else.
            let said = tr!(
                "文件传好了，打开「发链接」就能复制链接",
                "Your files are ready. Open Send Link to copy the link."
            );
            state.remote.notify(said, Level::Info);
        }
        self.want(state, Want::List);
        state.draw();
    }

    /// Draws how far it is, and keeps it.
    fn watch(self: &Arc<Hub>, serial: u64) {
        let (mut saved, mut had, mut warned) = (Instant::now(), None, false);
        loop {
            std::thread::sleep(TICK);
            let mut state = self.lock();
            let Some(job) = state.job.as_mut().filter(|j| j.serial == serial) else {
                return;
            };
            job.sample(Instant::now());
            if saved.elapsed() >= SAVE && had.as_ref() != Some(&job.kept.done) {
                saved = Instant::now();
                if kept::save(&self.folder(), &job.kept).is_some() {
                    had = Some(job.kept.done.clone());
                } else if !std::mem::replace(&mut warned, true) {
                    state.warn(tr!(
                        "进度存不下来，硬盘可能满了。传完之前请不要关掉 FinalTools",
                        "Progress couldn’t be saved. Your drive may be full. Don’t quit FinalTools until sending is finished."
                    ));
                }
            }
            state.draw();
        }
    }

    pub fn quit(&self) {
        let state = self.lock();
        if let Some(job) = &state.job {
            let _ = kept::save(&self.folder(), &job.kept);
        }
    }

    // What the person does.

    /// The strong button, and Enter.
    pub fn main(self: &Arc<Hub>, state: &mut State) {
        use panel::View;
        state.deleting = None;
        match panel::view(state) {
            View::All => state.all = false,
            View::Login | View::Waiting => state.remote.sign_in(),
            View::Idle => self.choose(state),
            View::Ready => self.make(state),
            View::Job => {
                let out = !state.signed_in();
                let Some(job) = &mut state.job else { return };
                match job.why() {
                    Some(Why::Pass) if out => state.remote.sign_in(),
                    Some(Why::Pass) => {
                        job.go_on();
                        state.ask_pass();
                    }
                    Some(_) => job.go_on(),
                    None => {}
                }
            }
            View::Done => self.copy_done(state),
            View::Update | View::Making => {}
        }
    }

    pub fn choose(self: &Arc<Hub>, state: &mut State) {
        if std::mem::replace(&mut state.choosing, true) {
            return;
        }
        self.aside(|hub| {
            let chosen = hub.desktop.choose();
            hub.lock().choosing = false;
            hub.add(chosen);
        });
    }

    /// Files and folders that were handed over. Looking into folders may take a while.
    pub fn take(self: &Arc<Hub>, paths: Vec<PathBuf>) {
        self.aside(move |hub| hub.add(paths));
    }

    fn add(self: &Arc<Hub>, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let Found { items, lost } = files::collect(&paths);
        self.change(|state| {
            if lost > 0 {
                state.warn(&trf!(
                    zh: ("有 {lost} 个文件或文件夹读不到，没有加进来"),
                    en: (
                        "{} couldn’t be read and {} added",
                        lang::count(lost, "file or folder", "files or folders"),
                        if lost == 1 { "wasn’t" } else { "weren’t" }
                    )
                ));
            }
            let busy = state.making || state.job.is_some() || state.done.is_some();
            let to = if busy {
                &mut state.next
            } else {
                (state.said, state.room) = (None, false);
                &mut state.files
            };
            merge_files(to, items);
            state.all = false;
        });
    }

    fn make(self: &Arc<Hub>, state: &mut State) {
        if panel::too_much(state).is_some() || state.files.is_empty() {
            return;
        }
        let order = Order {
            items: state.files.clone(),
            days: state.days,
            password: (!state.password.is_empty()).then(|| state.password.clone()),
            max: state.max,
            // It was on the ticket, where nothing else stood in its place.
            warned: state.room || (panel::no_room(state) && state.said.is_none()),
        };
        (state.making, state.said) = (true, None);
        self.want(state, Want::Create(order));
    }

    /// The files go back to the ticket.
    pub fn call_off(self: &Arc<Hub>, state: &mut State) {
        let Some(job) = self.end(state) else { return };
        state.files = job.kept.items;
        let id = job.kept.id;
        // FinalTools asks for nothing the person did not just do; without a pass the site clears it up by itself.
        if state.pass().is_some() || state.account == Some(AccountState::Ready) {
            self.want(state, Want::Remove { id, told: false });
        }
    }

    pub fn another(self: &Arc<Hub>, state: &mut State) {
        state.done = None;
        state.files = std::mem::take(&mut state.next);
        (state.days, state.max, state.said) = (state.limits().days, None, None);
        state.room = false;
        state.password.clear();
    }

    pub fn copy_done(self: &Arc<Hub>, state: &State) {
        let Some((id, link)) = state.done.as_ref().map(|d| (d.id.clone(), d.link.clone())) else {
            return;
        };
        self.aside(move |hub| {
            let copied = hub.desktop.copy(&link);
            hub.change(|state| match state.done.as_mut().filter(|d| d.id == id) {
                Some(done) if copied => done.copied = true,
                Some(_) => state.warn(&CLIPBOARD),
                None => {}
            });
        });
    }

    /// The link of one before, if it works.
    pub fn copy(self: &Arc<Hub>, state: &State, id: &str) {
        let mut sends = state.listed.iter().flat_map(|l| &l.sends);
        if !sends.any(|s| s.id == id && s.state == "ready") {
            return;
        }
        let link = self.site.link(&format!("/s/{id}"));
        self.aside(move |hub| {
            let copied = hub.desktop.copy(&link);
            let state = hub.lock();
            if copied {
                state
                    .remote
                    .notify(tr!("链接已复制", "Link copied"), Level::Info);
            } else {
                state.warn(&CLIPBOARD);
            }
        });
    }

    pub fn keep(self: &Arc<Hub>, state: &mut State, id: String, days: u32) {
        self.want(state, Want::Keep { id, days });
    }

    pub fn remove(self: &Arc<Hub>, state: &mut State, id: String) {
        self.want(state, Want::Remove { id, told: true });
    }
}

/// Re-adding a file moves it to the end with its latest name and metadata.
fn merge_files(to: &mut Vec<Item>, mut items: Vec<Item>) {
    match items.as_slice() {
        [] => return,
        [one] => to.retain(|old| old.path != one.path),
        _ => {
            // Mark the last occurrence of each path before moving any of the borrowed paths.
            let mut paths = HashSet::with_capacity(items.len());
            let mut keep: Vec<_> = items.iter().rev().map(|i| paths.insert(&i.path)).collect();
            to.retain(|old| !paths.contains(&old.path));
            if paths.len() != items.len() {
                items.retain(|_| keep.pop().unwrap());
            }
        }
    }
    if to.is_empty() {
        *to = items;
    } else {
        to.extend(items);
    }
}

const UNREACHABLE: Text = Text::new(
    "连不上 yohaneowo.com，请检查网络后再试",
    "Couldn’t connect to yohaneowo.com. Check your network connection and try again.",
);

fn no_pass(outcome: PassOutcome) -> &'static str {
    match outcome {
        // With one there is nothing to say.
        PassOutcome::Granted { .. } => "",
        PassOutcome::Declined => tr!(
            "你没有允许，所以没有发",
            "You didn’t allow it, so nothing was sent"
        ),
        PassOutcome::Out => tr!("请先登录", "Sign in first"),
        PassOutcome::Again => tr!(
            "要重新登录一次，才能用账号发文件",
            "Sign in again to send files with your account"
        ),
        PassOutcome::Refused => tr!(
            "这个版本的 FinalTools 不能发链接",
            "This version of FinalTools can’t send links"
        ),
        PassOutcome::Unavailable => tr!(
            "发链接暂时没有开放，请稍后再试",
            "Send Link isn’t available right now. Try again later."
        ),
        PassOutcome::Unreachable => UNREACHABLE.s(),
    }
}

fn says(no: No, limits: Limits) -> String {
    match no {
        No::Unreachable => UNREACHABLE.s(),
        No::Pass => tr!(
            "登录失效了，请在 FinalTools 里重新登录",
            "Your sign-in has expired. Sign in again in FinalTools."
        ),
        No::Gone => tr!("它已经不在了", "It’s no longer there"),
        No::TooBig => return panel::too_big(limits),
        No::Full => tr!(
            "服务器现在满了，过一会儿再试",
            "The server is full right now. Try again later."
        ),
        No::TooMany | No::Today => tr!(
            "今天的次数用完了，明天再试",
            "You’ve reached today’s limit. Try again tomorrow."
        ),
        No::Slow => tr!(
            "太快了，过一会儿再试",
            "That was too many requests at once. Try again in a moment."
        ),
        No::Busy | No::Broken | No::Stopped | No::File | No::InUse | No::Changed => tr!(
            "服务器暂时没有回应，过一会儿再试",
            "The server isn’t responding right now. Try again later."
        ),
    }
    .into()
}

#[test]
fn readded_files_keep_their_last_position_and_metadata() {
    let item = |path: &str, version: u64| Item {
        path: path.into(),
        name: format!("name-{version}"),
        bytes: version,
        changed: version * 10,
    };
    let mut files = vec![
        item(r"C:\dir\a", 1),
        item(r"C:\dir\A", 2),
        item(r"\\server\share\b", 3),
        item(r"C:\dir\c", 4),
    ];
    merge_files(
        &mut files,
        vec![
            item("C:/dir/a", 5),
            item(r"C:\dir\d", 6),
            item(r"\\server\share\.\b", 7),
            item(r"C:\dir\.\a", 8),
        ],
    );
    assert_eq!(
        files,
        [
            item(r"C:\dir\A", 2),
            item(r"C:\dir\c", 4),
            item(r"C:\dir\d", 6),
            item(r"\\server\share\.\b", 7),
            item(r"C:\dir\.\a", 8),
        ]
    );
    assert_eq!(files[4].path.as_os_str(), r"C:\dir\.\a");
}
