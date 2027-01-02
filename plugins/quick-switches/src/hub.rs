//! The thread that turns things on and off, and knows what is on.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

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
    /// A microphone was connected, or taken away.
    Devices,
    Page(Sender<Page>),
    /// Answered with whether it is kept.
    Set(String, Value, Sender<bool>),
    End(Sender<()>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mic {
    pub id: String,
    pub muted: bool,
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
    /// The microphones that can be used now.
    fn mics(&mut self) -> Vec<Mic>;
    fn mute(&mut self, mic: &str, muted: bool) -> bool;
    /// Whether [`Order::Devices`] is to be told.
    fn listen(&mut self, on: bool);
}

pub struct Hub<W> {
    world: W,
    folder: PathBuf,
    kept: Kept,
    awake: Option<Awake>,
    /// The microphones that were there since they were muted here: one that comes later is muted too. None while they are not.
    guarded: Option<HashSet<String>>,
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

fn together(mics: &[Mic]) -> Mics {
    match mics {
        [] => Mics::None,
        all if all.iter().all(|m| m.muted) => Mics::Muted,
        _ => Mics::Heard,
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
        let mics = hub.world.mics();
        if on.muted && mics.iter().all(|m| m.muted) {
            hub.guard(mics);
        }
        hub.keep();
        hub
    }

    /// Until told to end.
    pub fn work(mut self, orders: &Receiver<Order>) {
        loop {
            let order = match self.wait() {
                Some(time) => orders.recv_timeout(time),
                None => orders.recv().map_err(RecvTimeoutError::from),
            };
            match order {
                Ok(Order::End(done)) => {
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

    /// How long there is nothing to do.
    fn wait(&self) -> Option<Duration> {
        if self.open.is_some() {
            return Some(LOOKS);
        }
        let awake = self.awake.filter(|a| a.minutes > 0)?;
        let left = awake.until.saturating_sub(self.world.now());
        Some(Duration::from_secs(left.clamp(1, WAITS)))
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
            Order::Devices => {
                self.newcomers();
                self.look();
            }
            Order::Page(answer) => {
                let _ = answer.send(page::of(&self.kept));
            }
            Order::Set(id, value, answer) => {
                let before = self.kept.clone();
                let set =
                    page::set(&mut self.kept, &id, &value) && self.kept.write(&self.folder).is_ok();
                if !set {
                    self.kept = before;
                } else if self.awake.is_some() {
                    // In use at once.
                    self.world.hold(Some(self.kept.screen));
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

    fn mute(&mut self, muted: bool) -> bool {
        let mut mics = self.world.mics();
        for mic in mics.iter_mut().filter(|m| m.muted != muted) {
            if self.world.mute(&mic.id, muted) {
                mic.muted = muted;
            }
        }
        let done = mics.iter().all(|m| m.muted == muted);
        if muted {
            self.guard(mics);
        } else {
            self.unguard();
        }
        done
    }

    fn guard(&mut self, mics: Vec<Mic>) {
        self.guarded = Some(mics.into_iter().map(|m| m.id).collect());
        self.world.listen(true);
    }

    fn unguard(&mut self) {
        if self.guarded.take().is_some() {
            self.world.listen(false);
        }
    }

    /// Mutes the microphones that came since the others were muted, unless the person turned one of those on elsewhere.
    fn newcomers(&mut self) {
        let mics = self.world.mics();
        let Some(guarded) = &mut self.guarded else {
            return;
        };
        if mics.iter().any(|m| guarded.contains(&m.id) && !m.muted) {
            self.unguard();
            return self.keep();
        }
        for mic in mics {
            if mic.muted || self.world.mute(&mic.id, true) {
                guarded.insert(mic.id);
            }
        }
    }

    /// Looks at how everything is now, ends what is over, and draws that.
    fn look(&mut self) {
        let now = self.world.now();
        if self.awake.is_some_and(|a| a.minutes > 0 && a.until <= now) {
            self.does(Some(Deed::Sleep));
        }
        if self.open.is_some() {
            let (dark, mics) = (self.world.dark(), together(&self.world.mics()));
            if let Some(open) = &mut self.open {
                (open.dark, open.mics) = (dark, mics);
            }
            self.draw();
        }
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

    /// Writes down what is on. Where that is not possible it is off after FinalTools starts the next time, and no more.
    fn keep(&mut self) {
        let on = On {
            login: self.world.login(),
            awake: self.awake,
            muted: self.guarded.is_some(),
        };
        self.kept.on = Some(on).filter(|on| on.awake.is_some() || on.muted);
        let _ = self.kept.write(&self.folder);
    }
}

#[cfg(test)]
mod tests;
