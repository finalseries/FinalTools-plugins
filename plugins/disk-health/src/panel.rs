//! The panel. [`state`] is what it is about, [`tree`] how that is shown, in the words of [`words`]. Here are the threads: one
//! for each disk that is being asked, and they end with what they do.

mod state;
#[cfg(test)]
mod tests;
mod tree;
mod words;

use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use ft_plugin_guest::core::protocol::ToPlugin;
use ft_plugin_guest::core::ui::Tree;
use ft_plugin_guest::{Host, Plugin, Remote};

use disk_smart::ask::Found;
use disk_smart::worker::Places;

use crate::desktop::{Desktop, Gone, Heard, Windows};
use state::{Job, State, Work};

/// How long `Open` waits for the disks, so that the first tree has them.
const FIRST: Duration = Duration::from_millis(200);
/// Between two looks at whether a process that was ended is gone.
const LOOK: Duration = Duration::from_secs(1);

pub struct DiskHealth {
    crew: Crew,
    panel: Option<Arc<Mutex<Panel>>>,
}

#[derive(Clone)]
struct Crew {
    desktop: Arc<dyn Desktop>,
    /// The disks that are being asked, for whichever panel, also one that is closed.
    held: Arc<Mutex<Vec<Held>>>,
    /// One looks where the disks are at a time.
    looks: Arc<Mutex<()>>,
    /// The panel that is open, if one is.
    shown: Arc<Mutex<Weak<Mutex<Panel>>>>,
    /// Off in tests, which do it step by step.
    threads: bool,
}

struct Held {
    /// Without a name when it was asked where all of them are: nobody knows which one it waits for.
    found: Found,
    /// Its process was ended, and may still be there.
    gone: Option<Gone>,
}

struct Panel {
    state: State,
    remote: Remote,
    drawn: Option<Tree>,
    /// `Open` still waits for the disks.
    opening: bool,
    closed: bool,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Default for DiskHealth {
    fn default() -> DiskHealth {
        DiskHealth::with(Arc::new(Windows), true)
    }
}

impl DiskHealth {
    fn with(desktop: Arc<dyn Desktop>, threads: bool) -> DiskHealth {
        let (held, looks, shown) = Default::default();
        DiskHealth {
            crew: Crew {
                desktop,
                held,
                looks,
                shown,
                threads,
            },
            panel: None,
        }
    }

    fn open(&mut self, host: &Host) {
        self.close();
        let mut state = State::new(host.takes_rings(), host.takes_stacks());
        let look = state.look();
        let panel = Arc::new(Mutex::new(Panel {
            state,
            remote: host.remote(),
            drawn: None,
            opening: true,
            closed: false,
        }));
        // Gone once the disks are there.
        let (there, wait) = channel::<()>();
        let (crew, shown) = (self.crew.clone(), Arc::downgrade(&panel));
        *lock(&self.crew.shown) = shown.clone();
        self.crew.aside(move || {
            crew.carry(&shown, look);
            drop(there);
        });
        let _ = wait.recv_timeout(FIRST);
        let mut shown = lock(&panel);
        shown.opening = false;
        shown.draw();
        drop(shown);
        self.panel = Some(panel);
    }

    fn close(&mut self) {
        if let Some(panel) = self.panel.take() {
            lock(&panel).closed = true;
        }
    }

    fn change(&self, change: impl FnOnce(&mut State) -> Option<Work>) {
        let Some(panel) = &self.panel else { return };
        let work = {
            let mut shown = lock(panel);
            let work = change(&mut shown.state);
            shown.draw();
            work
        };
        if let Some(work) = work {
            let (crew, panel) = (self.crew.clone(), Arc::downgrade(panel));
            self.crew.aside(move || crew.carry(&panel, work));
        }
        self.crew.ask_next();
    }
}

impl Plugin for DiskHealth {
    fn started(&mut self, host: &mut Host) {
        lang::told(&host.language());
    }

    fn language(&mut self, language: &str, _: &mut Host) {
        lang::told(language);
        if let Some(panel) = &self.panel {
            lock(panel).draw();
        }
    }

    fn handle(&mut self, message: ToPlugin, _: &[u8], host: &mut Host) {
        match message {
            ToPlugin::Open { .. } => self.open(host),
            ToPlugin::Close => self.close(),
            ToPlugin::Input { text } => self.change(|s| {
                s.typed(&text);
                None
            }),
            ToPlugin::Event { event } => self.change(|s| s.event(event)),
            _ => {}
        }
    }

    fn quit(&mut self, _: &mut Host) {
        // Who asks a disk just now ends with this process.
        self.close();
    }
}

impl Crew {
    fn aside(&self, work: impl FnOnce() + Send + 'static) {
        if self.threads {
            std::thread::spawn(work);
        } else {
            work();
        }
    }

    /// What is done to the state, unless the panel is closed.
    fn tell(&self, panel: &Weak<Mutex<Panel>>, what: impl FnOnce(&mut State)) {
        let Some(shown) = panel.upgrade() else { return };
        let mut shown = lock(&shown);
        if !shown.closed {
            what(&mut shown.state);
            shown.draw();
        }
    }

    fn carry(&self, panel: &Weak<Mutex<Panel>>, work: Work) {
        match work {
            Work::Look => {
                let disks = self.desktop.disks();
                let (places, late) = match &disks {
                    Ok(all) if !all.is_empty() => self.places(),
                    _ => (None, false),
                };
                self.tell(panel, |s| s.found(disks, places.as_ref()));
                if late {
                    return self.wait_for(&Found::default());
                }
            }
            Work::Copy(text) => {
                let copied = self.desktop.copy(&text);
                self.tell(panel, |s| s.copied(copied));
            }
        }
        self.ask_next();
    }

    /// Where the disks are, and whether that took too long and is not over yet.
    fn places(&self) -> (Option<Places>, bool) {
        let _one = lock(&self.looks);
        // It may be any of them that does not answer, so they are not all opened once more.
        if self.holds(&Found::default()) {
            return (None, false);
        }
        let (places, gone) = self.desktop.places();
        let late = gone.and_then(still);
        let waits = late.is_some();
        if waits {
            let (found, gone) = (Found::default(), late);
            lock(&self.held).push(Held { found, gone });
        }
        (places, waits)
    }

    /// Whether a process that was ended is still there.
    fn holds(&self, found: &Found) -> bool {
        let mut held = lock(&self.held);
        held.retain_mut(|h| !h.gone.as_mut().is_some_and(|gone| gone()));
        held.iter().any(|h| h.found == *found && h.gone.is_some())
    }

    /// Somebody may wait for that one to be gone, and nothing else would tell.
    fn wait_for(&self, found: &Found) {
        while self.threads && self.holds(found) {
            std::thread::sleep(LOOK);
        }
        self.ask_next();
    }

    /// Asks as many disks as may be asked now, for the panel that is open.
    fn ask_next(&self) {
        let panel = lock(&self.shown).clone();
        while let Some(job) = self.next(&panel) {
            let (crew, panel) = (self.clone(), panel.clone());
            self.aside(move || crew.ask(&panel, &job));
        }
    }

    fn next(&self, panel: &Weak<Mutex<Panel>>) -> Option<Job> {
        // Two threads may look for the next one: it is held before the other looks.
        let mut held = lock(&self.held);
        held.retain_mut(|h| !h.gone.as_mut().is_some_and(|gone| gone()));
        let shown = panel.upgrade()?;
        let mut shown = lock(&shown);
        if shown.closed {
            return None;
        }
        let at: Vec<_> = held.iter().map(|h| h.found.controller.as_str()).collect();
        let job = shown.state.next(&at)?;
        let (found, gone) = (job.found.clone(), None);
        held.push(Held { found, gone });
        shown.draw();
        Some(job)
    }

    fn ask(&self, panel: &Weak<Mutex<Panel>>, job: &Job) {
        let mut heard = self.desktop.ask(&job.found, job.wake, job.by_hand);
        let mut late = None;
        if let Heard::Late(gone) = &mut heard {
            late = still(std::mem::replace(gone, Box::new(|| true)));
        }
        let waits = late.is_some();
        let mut held = lock(&self.held);
        // Nobody else asks at the same controller, so it is there once.
        if let Some(n) = held.iter().position(|h| h.found == job.found) {
            match late {
                Some(_) => held[n].gone = late,
                None => drop(held.swap_remove(n)),
            }
        }
        drop(held);
        let at = self.desktop.clock();
        self.tell(panel, |s| s.heard(job, heard, at));
        self.ask_next();
        if waits {
            self.wait_for(&job.found);
        }
    }
}

fn still(mut gone: Gone) -> Option<Gone> {
    (!gone()).then_some(gone)
}

impl Panel {
    /// Sends what is shown now, if that is not what was sent last.
    fn draw(&mut self) {
        if self.closed || self.opening {
            return;
        }
        let tree = tree::tree(&self.state);
        if self.drawn.as_ref() != Some(&tree) {
            self.remote.ui(tree.clone());
            self.drawn = Some(tree);
        }
    }
}
