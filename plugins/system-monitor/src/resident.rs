//! The process FinalTools starts (09). It has no window of its own to be seen, reads nothing of this computer unless the history is on ([`crate::history`]), and draws
//! nothing but an icon: when the person wants the window, it starts the program once more for that ([`crate::app`]), and
//! when that is closed it ends, or stays with the icon if the person has chosen so.
//!
//! [`life`] decides, [`tray`] is what is asked of Windows, and [`child`] is the other process.

mod child;
pub mod life;
#[allow(unsafe_code)]
mod tray;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ft_plugin_guest::Remote;

use crate::between::{Hello, ToWindow};
use crate::diagnostics::{self, note, Event as Noted};
use crate::disk::Folder;
use crate::history::recording::History;
use crate::history::shelf;
use crate::history::talk::Ask;
use crate::keys::{layouts, Keys, NotKeys};
use crate::running::{self, Process};
use crate::settings::store::{Failure, State, Store};
use crate::settings::{plan, ITEMS, SHORTCUT};
use crate::{system, words};
use child::Child;
use life::{Event, Hands, Kept, Life};
use tray::{Heard, Tray};

/// How long the last minute may take to be written, of the two seconds there are for the end.
const LAST: Duration = Duration::from_millis(400);

/// The way to [`Life`] from any thread. What is sent before there is anybody to take it waits.
#[derive(Clone)]
pub struct Way {
    to: Sender<Event>,
    window: Arc<AtomicIsize>,
}

impl Way {
    pub fn new() -> (Way, Receiver<Event>) {
        let (to, from) = channel();
        let window = Arc::default();
        (Way { to, window }, from)
    }

    pub fn send(&self, event: Event) {
        if self.to.send(event).is_ok() {
            tray::wake(self.window.load(Ordering::Acquire));
        }
    }
}

pub struct Start {
    pub remote: Remote,
    pub folder: Folder,
    pub elevated: bool,
    /// FinalTools' process as it says it.
    pub host: Option<u32>,
    pub way: Way,
    pub events: Receiver<Event>,
    /// Without a window, and by these settings. None when a window is to be opened.
    pub stays: Option<Kept>,
}

/// What is in the settings. None when they cannot be read. Nothing is written.
pub fn kept(folder: Folder) -> Option<Kept> {
    let has_history = shelf::is_there(&folder);
    let state = Store::open(folder, &ITEMS, has_history).state();
    match &state {
        State::Ready(ready) => Some(Kept {
            keys: Keys::of_choice(ready.values[SHORTCUT]),
            plan: plan(&state),
        }),
        _ => None,
    }
}

/// Until the program ends.
pub fn run(start: Start) {
    let parent = system::host_process();
    let mark = Mark {
        folder: start.folder.clone(),
        own: system::own_process(),
        host: parent,
    };
    let Some(tray) = Tray::new() else {
        return system::explain(&words::NAME.text(), &words::NO_WINDOW.text());
    };
    mark.put();
    start.way.window.store(tray.number(), Ordering::Release);
    let stays = start.remote.stays();
    let to = start.way.clone();
    let tell = move |told| to.send(Event::History(told));
    let history = History::start(start.folder.clone(), tell);
    let machine = Machine {
        history: history.clone(),
        tray,
        child: None,
        way: start.way.clone(),
        remote: start.remote,
        folder: start.folder,
    };
    let parent = parent.map(|p| p.id);
    let mut life = Life::new(machine, start.elevated, start.host, parent, stays);
    note(Noted::ResidentStarted(start.stays.is_some()));
    if let Some(kept) = start.stays {
        life.begin(kept, Instant::now());
    }
    let run = Rc::new(Run {
        life: RefCell::new(life),
        events: start.events,
        way: start.way,
        mark,
        history,
    });
    let own = run.clone();
    tray::listen(Rc::new(move |heard| own.hear(heard)));
    // What came before there was a window to be woken by.
    run.goes_on();
    tray::pump();
    run.history.finish(LAST);
    run.mark.remove();
    note(Noted::ResidentEnded);
    diagnostics::finish(Duration::from_millis(300));
}

/// By which the next start knows how this one ended ([`running`]).
struct Mark {
    folder: Folder,
    own: Process,
    host: Option<Process>,
}

impl Mark {
    fn put(&self) {
        if let Err(e) = running::mark(&self.folder, self.own, self.host) {
            note(Noted::MarkNotWritten(Failure::from(e).code()));
        }
    }

    fn remove(&self) {
        let _ = running::unmark(&self.folder, self.own);
    }
}

struct Run {
    life: RefCell<Life<Machine>>,
    events: Receiver<Event>,
    way: Way,
    mark: Mark,
    history: History,
}

impl Run {
    /// Called for whatever Windows has for the icon's window, and that also while its menu is open.
    fn hear(&self, heard: Heard) {
        match heard {
            Heard::Wake => {}
            // Also wakes it, for when this comes in the middle of something else.
            Heard::Event(event) => self.way.send(event),
            Heard::Look => {
                if let Ok(mut life) = self.life.try_borrow_mut() {
                    if !life.hands.tray.redraw() {
                        self.way.send(Event::Taskbar);
                    }
                }
            }
            Heard::SessionEnds(true) => {
                self.history.finish(LAST);
                self.mark.remove();
                note(Noted::ResidentEnded);
                diagnostics::finish(Duration::from_millis(300));
            }
            Heard::SessionEnds(false) => self.mark.put(),
        }
        self.goes_on();
    }

    fn goes_on(&self) {
        // Whoever is at it already comes to the rest, too.
        let Ok(mut life) = self.life.try_borrow_mut() else {
            return;
        };
        while !life.is_over() {
            match self.events.try_recv() {
                Ok(event) => life.take(event, Instant::now()),
                Err(_) => break,
            }
        }
        let now = Instant::now();
        if !life.is_over() && life.due().is_some_and(|due| due <= now) {
            life.wait(now);
        }
        let due = life
            .due()
            .map(|due| due.saturating_duration_since(Instant::now()));
        match life.is_over() {
            true => life.hands.tray.ends(),
            false => life.hands.tray.wakes_in(due),
        }
    }
}

/// Windows, FinalTools and the window's process.
struct Machine {
    history: History,
    tray: Tray,
    child: Option<Child>,
    way: Way,
    remote: Remote,
    folder: Folder,
}

impl Hands for Machine {
    fn starts(&mut self, number: u64, hello: Hello) -> bool {
        if !hello.minimized {
            // Until the window is there the person may have let go of a key, and that goes to the program that is in front:
            // then this one could not pass on any more that it may come forward.
            self.tray.comes_first();
        }
        match Child::start(number, hello, self.way.clone()) {
            Ok(child) => {
                // What the person did last was done here, or in FinalTools for this process.
                system::let_come_forward(child.id());
                self.child = Some(child);
                true
            }
            Err(e) => {
                note(Noted::WindowNotStarted(e.raw_os_error().unwrap_or(-1)));
                system::explain(&words::NAME.text(), &words::NO_WINDOW.text());
                false
            }
        }
    }

    fn says(&mut self, what: ToWindow) {
        if let Some(child) = &self.child {
            if matches!(what, ToWindow::Show { .. } | ToWindow::End) {
                system::let_come_forward(child.id());
            }
            child.say(what);
        }
    }

    fn kills(&mut self) {
        if let Some(child) = &mut self.child {
            note(Noted::WindowEndedByForce);
            child.kill();
        }
    }

    fn icon(&mut self, is_open: Option<bool>) -> bool {
        #[cfg(feature = "trial")]
        if crate::trial::wants("icon-fails") && is_open.is_some() {
            return false;
        }
        self.tray.icon(is_open)
    }

    fn gives_up(&mut self) {
        note(Noted::NoIcon);
    }

    fn has_taskbar(&self) -> bool {
        tray::has_taskbar()
    }

    fn keys(&mut self, keys: Option<Keys>) -> Result<(), NotKeys> {
        // There may be another layout since one of the settings was chosen. It stays the one that is chosen, and is not had.
        let done = match keys.map_or(Ok(None), layouts::writes) {
            Ok(Some(what)) => Err(NotKeys::Writes(what)),
            Ok(None) => self.tray.keys(keys),
            Err(why) => Err(why),
        };
        // Only that it failed and why, and never which it was (SM-REQ-939).
        if let Err(why) = done {
            note(Noted::KeysNotGiven(match why {
                NotKeys::Taken => 0,
                NotKeys::Refused(code) => code,
                NotKeys::Writes(_) => -1,
            }));
        }
        done
    }

    fn history(&mut self, ask: Ask) {
        self.history.ask(ask);
    }

    fn history_is_seen(&mut self, is: bool) {
        self.history.window(is);
    }

    fn reads(&mut self, after: u64) {
        let (folder, way) = (self.folder.clone(), self.way.clone());
        std::thread::spawn(move || way.send(Event::Read(after, kept(folder))));
    }

    fn stay(&mut self, on: bool) {
        self.remote.stay(on);
    }

    fn opened(&mut self) {
        self.remote.opened();
    }

    fn closed(&mut self) {
        self.remote.close();
    }
}
