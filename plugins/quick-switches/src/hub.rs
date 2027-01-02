//! The thread that turns things on and off, and knows what is on.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::settings::{Page, Value};
use ft_plugin_guest::core::ui::{Event, Tree};
use ft_plugin_guest::Remote;
use lang::tr;
use shown_pictures::Pictures;

use crate::kept::{Awake, Kept, On};
use crate::page;
use crate::panel::{Deed, Look, Mics, ACTIONS, ALL, ENTER, LENGTHS, SIGNS};
use crate::typed::{self, Typed};
use crate::words::Clock;
use crate::Switch;

/// How often the panel looks for what was changed elsewhere.
const LOOKS: Duration = Duration::from_secs(1);
/// The longest wait for the end of being awake: the clock may be set, and time goes by while the PC sleeps.
const WAITS: u64 = 30;

/// What the thread is told.
#[derive(Debug)]
pub enum Order {
    /// The way to the person, also with no panel open.
    Start(Remote),
    /// Answered when the first tree is sent.
    Open(Remote, Sender<()>),
    Input(String),
    Event(Event),
    Close,
    /// Something may be another way now: the theme, the language.
    Look,
    /// A microphone was connected.
    Devices,
    /// This microphone can be heard again, as [`World::watch`] was told with this number. It may be gone already.
    Heard(String, u32),
    /// This microphone was taken away: when it is there again it is one that comes.
    Gone(String),
    /// The PC was asleep.
    Woke,
    Page(Sender<Page>),
    /// Answered with whether it is kept, if it was not given up before it was begun.
    Set(String, Value, Claim, Sender<bool>),
    End(Sender<()>),
}

/// Whoever takes it first has it: the one who begins what was ordered, or the one who waited for that too long.
#[derive(Clone, Debug, Default)]
pub struct Claim(Arc<AtomicBool>);

impl Claim {
    pub fn take(&self) -> bool {
        !self.0.swap(true, Ordering::AcqRel)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mic {
    pub id: String,
    /// None where Windows does not say.
    pub muted: Option<bool>,
}

/// What Windows does for this.
pub trait World {
    /// Seconds since 1970.
    fn now(&self) -> u64;
    fn clock(&self, at: u64) -> Clock;
    /// The person's sign-in, another one each time.
    fn login(&self) -> String;
    /// Keeps the PC awake, and the display on with `Some(true)`, until told otherwise. False where Windows does not.
    fn hold(&mut self, screen: Option<bool>) -> bool;
    /// What apps are told to look like.
    fn dark(&mut self) -> bool;
    fn set_dark(&mut self, dark: bool, taskbar: bool) -> bool;
    /// The microphones that can be used now. None where Windows does not say which there are.
    fn mics(&mut self) -> Option<Vec<Mic>>;
    fn mute(&mut self, mic: &str, muted: bool) -> bool;
    /// Whether [`Order::Devices`] and [`Order::Gone`] are to be told. False where Windows does not.
    fn listen(&mut self, on: bool) -> bool;
    /// Tells [`Order::Heard`], with `turn`, when one of these can be heard again, and of no others. False where one of them cannot be
    /// watched.
    fn watch(&mut self, mics: &HashSet<String>, turn: u32) -> bool;
}

pub struct Hub<W> {
    world: W,
    folder: PathBuf,
    kept: Kept,
    /// What was kept could not be read yet, so nothing is written over it.
    unread: bool,
    /// Whether the person turned being awake, and the microphones, on or off before that.
    acted: [bool; 2],
    remote: Option<Remote>,
    awake: Option<Awake>,
    /// The microphones that are there and were muted here: one that comes later is muted too. None while they are not.
    guarded: Option<HashSet<String>>,
    /// All that were among those this time, but for what Windows said is gone: one may be heard of after it was missed here.
    met: HashSet<String>,
    /// Which time of being muted this is: what is heard of an earlier one does not end it.
    turn: u32,
    /// They were muted before this was started again. That goes on when it is known that none of them was turned on meanwhile.
    resumes: bool,
    /// Not all of them are muted and watched for sure, so that is tried again.
    again: bool,
    /// One that came can be heard, as Windows did not mute it.
    loud: bool,
    /// Windows does not tell of those that come.
    deaf: bool,
    /// What is on could not be written down yet.
    unkept: bool,
    /// Whether the person was told of the last three.
    said: [bool; 3],
    /// When everything was looked at last.
    looked: Instant,
    open: Option<Open>,
}

struct Open {
    remote: Remote,
    pictures: Pictures,
    sent: Option<Tree>,
    dark: bool,
    mics: Mics,
    typed: Typed,
    at: Switch,
    marked: bool,
}

/// Muted is said only where every one of them is known to be.
fn together(mics: Option<&[Mic]>) -> Mics {
    match mics {
        Some([]) => Mics::None,
        Some(all) if all.iter().any(|m| m.muted == Some(false)) => Mics::Heard,
        Some(all) if all.iter().all(|m| m.muted == Some(true)) => Mics::Muted,
        _ => Mics::Unknown,
    }
}

impl<W: World> Hub<W> {
    /// What was on in this sign-in goes on.
    pub fn new(world: W, folder: PathBuf) -> Hub<W> {
        let mut hub = Hub {
            world,
            folder,
            kept: Kept::default(),
            unread: true,
            acted: [false; 2],
            remote: None,
            awake: None,
            guarded: None,
            met: HashSet::new(),
            turn: 0,
            resumes: false,
            again: false,
            loud: false,
            deaf: false,
            unkept: false,
            said: [false; 3],
            looked: Instant::now(),
            open: None,
        };
        hub.look();
        hub
    }

    /// Takes up what was kept as soon as it can be read. What the person did before that stands.
    fn recall(&mut self) {
        self.unkept = true;
        let Ok(kept) = Kept::read(&self.folder) else {
            return;
        };
        (self.kept, self.unread) = (kept, false);
        let login = self.world.login();
        let on = self
            .kept
            .on
            .take()
            .filter(|on| !login.is_empty() && on.login == login)
            .unwrap_or_default();
        let [awake, mics] = self.acted;
        if awake {
            if let Some(awake) = self.awake {
                self.kept.last = awake.minutes;
            }
            self.screen();
        } else if let Some(awake) = on
            .awake
            .filter(|a| a.minutes == 0 || a.until > self.world.now())
        {
            if self.world.hold(Some(self.kept.screen)) {
                self.awake = Some(awake);
            }
        }
        self.resumes = on.muted && !mics;
    }

    /// Until told to end.
    pub fn work(mut self, orders: &Receiver<Order>) {
        loop {
            let time = self.due();
            let order = match time {
                Some(Duration::ZERO) => Err(RecvTimeoutError::Timeout),
                Some(time) => orders.recv_timeout(time),
                None => orders.recv().map_err(RecvTimeoutError::from),
            };
            match order {
                Ok(Order::End(done)) => {
                    if self.unkept {
                        self.keep();
                    }
                    // What is on is kept for the next start; Windows lets the PC sleep again when the process ends.
                    let _ = done.send(());
                    return;
                }
                Ok(order) => self.hear(order),
                Err(RecvTimeoutError::Timeout) => self.look(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// How long until the next look. It counts from the last one, however much is told meanwhile: typing does not keep the PC awake.
    fn due(&self) -> Option<Duration> {
        Some(self.wait()?.saturating_sub(self.looked.elapsed()))
    }

    /// How long after a look there is nothing to do.
    fn wait(&self) -> Option<Duration> {
        if self.open.is_some() || self.loud {
            return Some(LOOKS);
        }
        let again = self.unkept || self.resumes || self.guarded.is_some() && self.again;
        let left = self
            .awake
            .filter(|a| a.minutes > 0)
            .map(|a| a.until.saturating_sub(self.world.now()));
        let wait = left.or(again.then_some(WAITS))?;
        Some(Duration::from_secs(wait.clamp(1, WAITS)))
    }

    pub fn hear(&mut self, order: Order) {
        match order {
            Order::Start(remote) => {
                self.remote = Some(remote);
                self.warn();
            }
            Order::Open(remote, done) => {
                self.remote = Some(remote.clone());
                let mut pictures = Pictures::default();
                for (id, sign) in SIGNS {
                    pictures.put(&remote, id, sign);
                }
                let open = Open {
                    remote,
                    pictures,
                    sent: None,
                    dark: false,
                    mics: Mics::None,
                    typed: Typed::Nothing,
                    at: Switch::Awake,
                    marked: false,
                };
                self.open = Some(open);
                self.look();
                let _ = done.send(());
            }
            Order::Close => self.open = None,
            Order::Input(text) => {
                if let Some(open) = &mut self.open {
                    open.typed = typed::read(&text);
                    self.draw();
                }
            }
            Order::Event(event) => self.event(event),
            Order::Look => self.look(),
            Order::Devices => self.look(),
            Order::Woke => self.wake(),
            Order::Gone(mic) => {
                self.met.remove(&mic);
                if let Some(guarded) = &mut self.guarded {
                    guarded.remove(&mic);
                    // When it is back it is watched anew.
                    self.world.watch(guarded, self.turn);
                }
                self.look();
            }
            Order::Heard(mic, turn) => {
                if turn == self.turn && self.met.contains(&mic) {
                    self.unguard();
                }
                self.look();
            }
            Order::Page(answer) => {
                let _ = answer.send(page::of(&self.kept));
            }
            Order::Set(id, value, claim, answer) => {
                if !claim.take() {
                    return;
                }
                if self.unread {
                    self.look();
                }
                let before = self.kept.clone();
                let set = !self.unread
                    && page::set(&mut self.kept, &id, &value)
                    && self.screen()
                    && self.kept.write(&self.folder).is_ok();
                if !set {
                    self.kept = before;
                    self.screen();
                }
                let _ = answer.send(set);
            }
            Order::End(done) => {
                let _ = done.send(());
            }
        }
    }

    fn event(&mut self, event: Event) {
        let Some(look) = self.seen() else { return };
        let (switch, deed) = match event {
            Event::RowClicked { list, row } if list == ALL => {
                let Some(switch) = Switch::of(&row) else {
                    return;
                };
                (switch, look.press(switch))
            }
            Event::RowButton { list, row, button } if list == ALL && row == Switch::Awake.id() => {
                let Some(minutes) = button.parse().ok().filter(|m| LENGTHS.contains(m)) else {
                    return;
                };
                (Switch::Awake, Some(look.choose(minutes)))
            }
            Event::Acted { id, action } if id == ACTIONS && action == ENTER => {
                let deed = look.enter();
                let Some(switch) = deed.map(Deed::switch) else {
                    return;
                };
                let (at, marked) = (look.at, look.marked);
                self.does(deed);
                // The keyboard stays where it was, if it was there.
                return self.point(switch, marked && at == switch);
            }
            Event::Chosen { id, option } if id == ALL => {
                let Some(switch) = Switch::of(&option) else {
                    return;
                };
                return self.point(switch, true);
            }
            _ => return,
        };
        self.does(deed);
        self.point(switch, false);
    }

    /// Enter is for `switch` from here on. What was typed is done with.
    fn point(&mut self, switch: Switch, marked: bool) {
        if let Some(open) = &mut self.open {
            (open.at, open.marked, open.typed) = (switch, marked, Typed::Nothing);
        }
        self.look();
    }

    fn does(&mut self, deed: Option<Deed>) {
        match deed.map(Deed::switch) {
            Some(Switch::Awake) => self.acted[0] = true,
            Some(Switch::Mic) => self.acted[1] = true,
            _ => {}
        }
        let done = match deed {
            None => return,
            Some(Deed::Awake(minutes)) => {
                let until = if minutes == 0 {
                    0
                } else {
                    self.world.now() + u64::from(minutes) * 60
                };
                let holds = self.world.hold(Some(self.kept.screen));
                if holds {
                    self.awake = Some(Awake { minutes, until });
                    self.kept.last = minutes;
                }
                holds
            }
            Some(Deed::Sleep) => {
                self.awake = None;
                self.world.hold(None)
            }
            Some(Deed::Dark(dark)) => self.world.set_dark(dark, self.kept.taskbar),
            Some(Deed::Mute(muted)) => self.mute(muted),
        };
        self.keep();
        if !done {
            self.tell(tr!(
                "Windows 没有照做，请再试一次",
                "Windows didn’t make the change. Try again"
            ));
        }
    }

    fn tell(&self, text: &str) {
        if let Some(remote) = &self.remote {
            remote.notify(text, Level::Warning);
        }
    }

    /// Goes on after the PC slept: Windows gives up what keeps it awake when the person lets it sleep.
    fn wake(&mut self) {
        self.look();
        if self.awake.is_none() {
            return;
        }
        self.world.hold(None);
        if !self.world.hold(Some(self.kept.screen)) {
            self.awake = None;
            self.keep();
            self.tell(tr!(
                "电脑睡眠过，保持唤醒没能接着开，已经关闭",
                "Your PC went to sleep, and Keep Awake couldn’t be turned on again"
            ));
            self.look();
        }
    }

    /// Whether the display stays on is what is set, if the PC is kept awake now.
    fn screen(&mut self) -> bool {
        self.awake.is_none() || self.world.hold(Some(self.kept.screen))
    }

    fn mute(&mut self, muted: bool) -> bool {
        self.resumes = false;
        if muted {
            return self.guard();
        }
        self.unguard();
        let Some(mics) = self.world.mics() else {
            return false;
        };
        let mut done = true;
        for mic in mics.iter().filter(|m| m.muted != Some(false)) {
            done &= self.world.mute(&mic.id, false);
        }
        done
    }

    /// Mutes them all, and those that come. False where not all are known to be muted then. Where one can be heard nothing goes on.
    fn guard(&mut self) -> bool {
        self.turn = self.turn.wrapping_add(1);
        self.world.watch(&HashSet::new(), self.turn);
        self.guarded = Some(HashSet::new());
        self.met.clear();
        self.mics();
        let mics = self.mics();
        if mics == Mics::Heard {
            self.unguard();
        }
        matches!(mics, Mics::Muted | Mics::None)
    }

    fn unguard(&mut self) {
        if self.guarded.take().is_some() {
            self.world.listen(false);
            self.world.watch(&HashSet::new(), self.turn);
            (self.again, self.loud, self.deaf) = (false, false, false);
            self.met.clear();
            self.keep();
        }
    }

    /// Looks at the microphones. While they are muted from here, those that are not known yet are muted as well, until the person turns on
    /// one that was.
    fn mics(&mut self) -> Mics {
        // Before they are read, or one that comes in between is missed.
        self.deaf = self.guarded.is_some() && !self.world.listen(true);
        let Some(mut mics) = self.world.mics() else {
            self.again = true;
            return Mics::Unknown;
        };
        let Some(mut guarded) = self.guarded.take() else {
            return together(Some(&mics));
        };
        if mics
            .iter()
            .any(|m| guarded.contains(&m.id) && m.muted == Some(false))
        {
            self.guarded = Some(guarded);
            self.unguard();
            return together(Some(&mics));
        }
        guarded.retain(|id| mics.iter().any(|m| m.id == *id));
        for mic in &mut mics {
            let new = mic.muted != Some(true) && !guarded.contains(&mic.id);
            if new && self.world.mute(&mic.id, true) && mic.muted.is_some() {
                mic.muted = Some(true);
            }
            if mic.muted == Some(true) {
                guarded.insert(mic.id.clone());
                self.met.insert(mic.id.clone());
            }
        }
        let known = mics
            .iter()
            .all(|m| m.muted.is_some() && guarded.contains(&m.id));
        self.again = !self.world.watch(&guarded, self.turn) || self.deaf || !known;
        self.guarded = Some(guarded);
        let mics = together(Some(&mics));
        self.loud = mics == Mics::Heard;
        mics
    }

    /// Looks at how everything is now, ends what is over, and draws that.
    fn look(&mut self) {
        if self.unread {
            self.recall();
        }
        let now = self.world.now();
        if self.awake.is_some_and(|a| a.minutes > 0 && a.until <= now) {
            self.does(Some(Deed::Sleep));
        }
        let mut mics = Mics::None;
        if self.open.is_some() || self.guarded.is_some() || self.resumes {
            mics = self.mics();
        }
        if self.resumes && mics != Mics::Unknown {
            self.resumes = false;
            // Where one of them was turned on meanwhile the person decides anew.
            if mics != Mics::Heard {
                self.guard();
                mics = self.mics();
            }
            self.unkept = true;
        }
        if self.unkept {
            self.keep();
        }
        if self.open.is_some() {
            let dark = self.world.dark();
            if let Some(open) = &mut self.open {
                (open.dark, open.mics) = (dark, mics);
            }
            self.draw();
        }
        self.warn();
        // Not before, or what is told would never be heard where all of this takes longer than until the next look.
        self.looked = Instant::now();
    }

    fn seen(&self) -> Option<Look> {
        let open = self.open.as_ref()?;
        Some(Look {
            awake: self.awake,
            last: self.kept.last,
            dark: open.dark,
            mics: open.mics,
            typed: open.typed,
            at: open.at,
            marked: open.marked,
            now: self.world.now(),
        })
    }

    fn draw(&mut self) {
        let Some(tree) = self.seen().map(|look| look.tree(|at| self.world.clock(at))) else {
            return;
        };
        let Some(open) = self
            .open
            .as_mut()
            .filter(|o| o.sent.as_ref() != Some(&tree))
        else {
            return;
        };
        open.pictures.show(&open.remote, tree.clone());
        open.sent = Some(tree);
    }

    /// Says once what the panel does not show.
    fn warn(&mut self) {
        let Some(remote) = &self.remote else { return };
        let all = [
            (
                // Nothing is lost by waiting for the panel with this.
                self.unkept && (self.open.is_some() || self.said[0]),
                tr!(
                    "这次的改动没有存下来。FinalTools 重新打开后，可能回到改动之前",
                    "This change couldn’t be saved. It may be undone when FinalTools restarts"
                ),
            ),
            (
                self.loud,
                tr!(
                    "有一个刚接上的麦克风还没有静音，正在重试",
                    "A microphone you just connected isn’t muted yet. Trying again"
                ),
            ),
            (
                self.deaf,
                tr!(
                    "之后接上的麦克风可能不会马上静音",
                    "A microphone you connect later may not be muted right away"
                ),
            ),
        ];
        for ((is, text), said) in all.into_iter().zip(&mut self.said) {
            if is && !*said {
                remote.notify(text, Level::Warning);
            }
            *said = is;
        }
    }

    /// Writes down what is on, for when FinalTools starts this again. Where that does not work it is tried again with every look.
    fn keep(&mut self) {
        let on = On {
            login: self.world.login(),
            awake: self.awake,
            muted: self.guarded.is_some() || self.resumes,
        };
        if self.unread {
            self.unkept = true;
            return;
        }
        self.kept.on = Some(on).filter(|on| on.awake.is_some() || on.muted);
        self.unkept = self.kept.write(&self.folder).is_err();
    }
}

#[cfg(test)]
mod tests;
