//! The panel. [`state`] is what it is about, [`tree`] how that is shown with [`rings`] and [`words`], and [`source`] the scan, of
//! which [`shot`] has what is on show, as [`order`] puts it. Here are the threads: one for each thing that takes long, and one that looks at a running scan a few times a second. They end with
//! the panel they were started for.

mod order;
mod rings;
mod shot;
mod source;
mod state;
#[cfg(test)]
mod tests;
mod tree;
mod words;

use std::any::Any;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::ToPlugin;
use ft_plugin_guest::core::ui::Tree;
use ft_plugin_guest::{Host, Plugin, Remote};

use crate::desktop::{Desktop, Windows};
use source::{Disk, Reader};
use state::{Done, State, Work};

/// Between two trees while a folder is being read.
const BEAT: Duration = Duration::from_millis(250);
/// How long `Open` waits for the drives, so that the first tree has them.
const FIRST: Duration = Duration::from_millis(250);
/// What the end waits for something that is being moved; FinalTools gives two seconds.
const LAST: Duration = Duration::from_millis(1_500);

pub struct DiskSpace {
    crew: Crew,
    panel: Option<Arc<Mutex<Panel>>>,
}

/// What does the work.
#[derive(Clone)]
struct Crew {
    desktop: Arc<dyn Desktop>,
    reader: Arc<dyn Reader>,
    /// Something is on its way to the recycle bin, for whichever panel.
    moving: Arc<AtomicBool>,
    /// So many moves the person said yes to are not over, or have not begun.
    waits: Arc<AtomicUsize>,
    /// Off in tests, which do it step by step.
    threads: bool,
}

/// One of [`Crew::waits`].
struct Waits(Arc<AtomicUsize>);

impl Waits {
    fn new(count: &Arc<AtomicUsize>) -> Waits {
        count.fetch_add(1, Ordering::AcqRel);
        Waits(count.clone())
    }
}

impl Drop for Waits {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

struct Panel {
    state: State,
    remote: Remote,
    drawn: Option<Tree>,
    /// `Open` still waits for the drives.
    opening: bool,
    closed: bool,
    /// The scan that is looked at, and what ends its thread by being dropped.
    beat: Option<(u32, Sender<()>)>,
}

fn lock(panel: &Mutex<Panel>) -> MutexGuard<'_, Panel> {
    panel.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Default for DiskSpace {
    fn default() -> DiskSpace {
        DiskSpace::with(Arc::new(Windows), Arc::new(Disk), true)
    }
}

impl DiskSpace {
    fn with(desktop: Arc<dyn Desktop>, reader: Arc<dyn Reader>, threads: bool) -> DiskSpace {
        DiskSpace {
            crew: Crew {
                desktop,
                reader,
                moving: Arc::default(),
                waits: Arc::default(),
                threads,
            },
            panel: None,
        }
    }

    fn open(&mut self, host: &Host) {
        self.close();
        let system = std::env::var("SystemDrive").unwrap_or("C:".into());
        let (rings, stacks) = (host.takes_rings(), host.takes_stacks());
        let state = State::new(self.crew.desktop.clone(), system, rings, stacks);
        let panel = Arc::new(Mutex::new(Panel {
            state,
            remote: host.remote(),
            drawn: None,
            opening: true,
            closed: false,
            beat: None,
        }));
        // Gone once the drives are there.
        let (there, wait) = channel::<()>();
        let (crew, shown) = (self.crew.clone(), Arc::downgrade(&panel));
        self.crew.aside(move || {
            crew.carry(&shown, Work::Drives);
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
            let mut shown = lock(&panel);
            shown.closed = true;
            shown.beat = None;
            shown.state.end();
            self.crew.let_go(&mut shown);
        }
    }

    fn wait_for_moves(&self) {
        let until = Instant::now() + LAST;
        while self.crew.waits.load(Ordering::Acquire) > 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn change(&self, change: impl FnOnce(&mut State) -> Option<Work>) {
        let Some(panel) = &self.panel else { return };
        let mut shown = lock(panel);
        let work = change(&mut shown.state);
        shown.draw();
        self.crew.let_go(&mut shown);
        drop(shown);
        if let Some(work) = work {
            let (crew, panel) = (self.crew.clone(), Arc::downgrade(panel));
            // From here on: the end may come before the thread does.
            let waits = matches!(work, Work::Recycle { .. }).then(|| Waits::new(&crew.waits));
            self.crew.aside(move || {
                crew.carry(&panel, work);
                drop(waits);
            });
        }
    }
}

impl Plugin for DiskSpace {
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

    fn started(&mut self, host: &mut Host) {
        lang::told(&host.language());
    }

    fn language(&mut self, language: &str, _: &mut Host) {
        lang::told(language);
        self.change(|s| {
            s.language();
            None
        });
    }

    fn quit(&mut self, _: &mut Host) {
        self.close();
        self.wait_for_moves();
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

    /// Of the scans that are over.
    fn let_go(&self, panel: &mut Panel) {
        let over = panel.state.over();
        if !over.is_empty() {
            self.aside(move || drop(over));
        }
    }

    /// Does it, and what comes of it, while the panel is there.
    fn carry(&self, panel: &Weak<Mutex<Panel>>, work: Work) {
        let mut next = Some(work);
        while let Some(work) = next.take() {
            // Until it is out of the scan as well: a folder the scan has open cannot be moved.
            let moves = matches!(work, Work::Recycle { .. });
            let _pause = moves.then(|| pause(panel));
            let done = self.work(work);
            let Some(shown) = panel.upgrade() else { return };
            let mut shown = lock(&shown);
            if shown.closed {
                return;
            }
            next = shown.state.did(done);
            shown.draw();
            self.let_go(&mut shown);
            if let Some(ended) = shown.needs_beat().filter(|_| self.threads) {
                let (crew, panel) = (self.clone(), panel.clone());
                std::thread::spawn(move || crew.beats(&panel, &ended));
            }
        }
    }

    fn work(&self, work: Work) -> Done {
        match work {
            Work::Drives => Done::Drives(self.desktop.drives()),
            Work::Choose => Done::Chosen(self.desktop.choose_folder()),
            Work::Start { turn, root } => Done::Started(turn, self.reader.start(&root)),
            Work::Settle { turn } => Done::Settled(turn, self.desktop.drives()),
            Work::Reveal(path) => {
                self.desktop.reveal(&path);
                Done::Revealed
            }
            Work::Recycle {
                turn,
                id,
                path,
                seen,
                told,
            } => {
                if self.moving.swap(true, Ordering::AcqRel) {
                    return Done::Recycled(turn, id, None);
                }
                let binned = self.desktop.recycle(&path, &seen, told);
                self.moving.store(false, Ordering::Release);
                Done::Recycled(turn, id, Some(binned))
            }
        }
    }

    /// Shows how far the scan is until it has ended, or `ended` says that nobody looks at it any more.
    fn beats(&self, panel: &Weak<Mutex<Panel>>, ended: &Receiver<()>) {
        while ended.recv_timeout(BEAT) == Err(RecvTimeoutError::Timeout) {
            if !self.beat(panel) {
                return;
            }
        }
    }

    /// Whether there is another one to come.
    fn beat(&self, panel: &Weak<Mutex<Panel>>) -> bool {
        let Some(shown) = panel.upgrade() else {
            return false;
        };
        let mut shown = lock(&shown);
        if shown.closed {
            return false;
        }
        shown.draw();
        let (live, work) = (shown.state.is_live(), shown.state.beat());
        drop(shown);
        let Some(work) = work else { return live };
        self.carry(panel, work);
        false
    }
}

/// Holds the scan until what it gives is dropped. Without the panel's lock, for it may wait.
fn pause(panel: &Weak<Mutex<Panel>>) -> Option<Box<dyn Any>> {
    let panel = panel.upgrade()?;
    let reading = lock(&panel).state.reading()?;
    Some(reading.pause())
}

impl Panel {
    /// Sends what is shown now, if that is not what was sent last.
    fn draw(&mut self) {
        if self.closed || self.opening {
            return;
        }
        let tree = tree::tree(&mut self.state);
        if self.drawn.as_ref() != Some(&tree) {
            self.remote.ui(tree.clone());
            self.drawn = Some(tree);
        }
    }

    /// What tells a new thread to end, if the scan needs one. The one of the scan before it ends with that.
    fn needs_beat(&mut self) -> Option<Receiver<()>> {
        let turn = self.state.turn();
        if !self.state.is_live() || self.beat.as_ref().is_some_and(|(t, _)| *t == turn) {
            return None;
        }
        let (alive, ended) = channel();
        self.beat = Some((turn, alive));
        Some(ended)
    }
}
