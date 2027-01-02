//! The thread that turns things on and off, and knows what is on.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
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
    Page(Sender<Page>),
    /// Answered with whether it is kept.
    Set(String, Value, Sender<bool>),
    End(Sender<()>),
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
    awake: Option<Awake>,
    /// The microphones that are there and were muted here: one that comes later is muted too. None while they are not.
    guarded: Option<HashSet<String>>,
    /// Which time of being muted this is: what is heard of an earlier one does not end it.
    turn: u32,
    /// They were muted before this was started again. That goes on when it is known that none of them was turned on meanwhile.
    resumes: bool,
    /// Not all of them are muted and watched for sure, so that is tried again.
    again: bool,
    /// Windows does not tell of those that come.
    deaf: bool,
    /// What is on could not be written down yet.
    unkept: bool,
    /// Whether the person was told of the one and the other.
    said: [bool; 2],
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
        let kept = Kept::read(&folder);
        let mut hub = Hub {
            world,
            folder,
            kept,
            awake: None,
            guarded: None,
            turn: 0,
            resumes: false,
            again: false,
            deaf: false,
            unkept: false,
            said: [false; 2],
            looked: Instant::now(),
            open: None,
        };
        let login = hub.world.login();
        let on = hub
            .kept
            .on
            .take()
            .filter(|on| !login.is_empty() && on.login == login)
            .unwrap_or_default();
        if let Some(awake) = on
            .awake
            .filter(|a| a.minutes == 0 || a.until > hub.world.now())
        {
            if hub.world.hold(Some(hub.kept.screen)) {
                hub.awake = Some(awake);
            }
        }
        (hub.resumes, hub.unkept) = (on.muted, true);
        hub.look();
        hub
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
        if self.open.is_some() {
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
            Order::Open(remote, done) => {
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
            Order::Gone(mic) => {
                if let Some(guarded) = &mut self.guarded {
                    guarded.remove(&mic);
                    // When it is back it is watched anew.
                    self.world.watch(guarded, self.turn);
                }
                self.look();
            }
            Order::Heard(mic, turn) => {
                let guarded = self.guarded.as_ref().filter(|_| turn == self.turn);
                if guarded.is_some_and(|g| g.contains(&mic)) {
                    self.unguard();
                }
                self.look();
            }
            Order::Page(answer) => {
                let _ = answer.send(page::of(&self.kept));
            }
            Order::Set(id, value, answer) => {
                let before = self.kept.clone();
                let set = page::set(&mut self.kept, &id, &value)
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
        if let Some(open) = self.open.as_ref().filter(|_| !done) {
            open.remote.notify(
                tr!(
                    "Windows 没有照做，请再试一次",
                    "Windows didn’t make the change. Try again"
                ),
                Level::Warning,
            );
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
            (self.again, self.deaf) = (false, false);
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
            }
        }
        let known = mics
            .iter()
            .all(|m| m.muted.is_some() && guarded.contains(&m.id));
        self.again = !self.world.watch(&guarded, self.turn) || self.deaf || !known;
        self.guarded = Some(guarded);
        together(Some(&mics))
    }

    /// Looks at how everything is now, ends what is over, and draws that.
    fn look(&mut self) {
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
            self.warn();
        }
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
        let Some(open) = &self.open else { return };
        let all = [
            (
                self.unkept,
                tr!(
                    "这次的改动没有存下来。FinalTools 重新打开后，可能回到改动之前",
                    "This change couldn’t be saved. It may be undone when FinalTools restarts"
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
                open.remote.notify(text, Level::Warning);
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
        self.kept.on = Some(on).filter(|on| on.awake.is_some() || on.muted);
        self.unkept = self.kept.write(&self.folder).is_err();
    }
}

#[cfg(test)]
mod tests;
