//! Reading a file that others go on using. A thread of its own holds it, and closes it at once when somebody wants to do
//! what they cannot while it is open here, also between two pieces, whatever the decoder is at then. Where Windows does not
//! tell of that, on a share, it is open only while a piece is on its way. Each time it is opened again it is made sure that
//! it is the same file, and noted when it changed.

use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::beside;
use crate::near::Near;
use crate::reason::Reason;
use crate::survey::{self, Surveyed};
use crate::win::{self, Departure, Event, Facts, Opened, Piece};

/// The most one piece is. From a disk this takes a few thousandths of a second.
const LARGE: usize = 1 << 20;
/// Where another computer's file starts, and how small its pieces get when they take long.
const START: usize = 32 << 10;
const SMALL: usize = 4 << 10;
/// Pieces of another computer's file are to take about this long: the file is held for one of them at a time, and what comes
/// slowly is to be seen coming.
const PIECE: Duration = Duration::from_millis(250);
/// After it was wanted, or while it is being put in place anew, the file may be missing or locked for a moment.
const SETTLE: Duration = Duration::from_millis(500);
/// Between two looks at it then. Whoever wanted it is through by the first.
const LOOK: Duration = Duration::from_millis(20);
/// Wanted this often at the same place, it is read there without being let go: somebody opens it all the time.
const WANTED: usize = 5;

/// Why reading ends early.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Failed(Reason),
    /// There is another file by its name now.
    Replaced,
    /// Its content went online since.
    Online,
}

impl From<Reason> for Fault {
    fn from(reason: Reason) -> Fault {
        Fault::Failed(reason)
    }
}

pub struct Source {
    facts: Facts,
    changed: bool,
    near: Arc<Near>,
    /// Set when something is asked of the thread, or nothing will be any more.
    wake: Arc<Event>,
    ask: Option<Sender<Ask>>,
    told: Receiver<Told>,
    thread: Option<JoinHandle<()>>,
}

enum Ask {
    /// A piece from there on, into this.
    Read(u64, Vec<u8>),
    Check,
    Rest,
}

struct Told {
    result: Result<usize, Fault>,
    into: Vec<u8>,
    changed: bool,
}

impl Source {
    /// `fetch`: reading may fetch from elsewhere, as the person asked for it.
    pub fn new(file: Surveyed, fetch: bool) -> Result<Source, Fault> {
        let failed = |_| Fault::Failed(Reason::Unreadable);
        let wake = Arc::new(Event::new().map_err(failed)?);
        let ((ask, asked), (tell, told)) = (channel(), channel());
        let (facts, woken) = (file.facts, wake.clone());
        let near = Arc::<Near>::default();
        let forgets = near.clone();
        let hold = move || Holder::new(file, fetch, forgets).run(&asked, &woken, &tell);
        let thread = std::thread::Builder::new().name("source".into());
        let thread = Some(thread.spawn(hold).map_err(|_| failed(0))?);
        Ok(Source {
            facts,
            changed: false,
            near,
            wake,
            ask: Some(ask),
            told,
            thread,
        })
    }

    /// As the file was when it was first looked at. More than that is not read, however it grows.
    pub fn facts(&self) -> &Facts {
        &self.facts
    }

    /// Whether what was read may be of more than one version.
    pub fn changed(&self) -> bool {
        self.changed
    }

    /// What is kept of it. It is empty as soon as somebody wants the file.
    pub(crate) fn near(&self) -> &Arc<Near> {
        &self.near
    }

    /// Reads one piece from `offset` on, at most `into`. 0 at the end, which comes early for a file that was cut.
    pub fn read(&mut self, offset: u64, into: &mut [u8]) -> Result<usize, Fault> {
        let most = into.len().min(LARGE);
        let told = self.ask(Ask::Read(offset, vec![0; most]))?;
        let read = told.result?;
        into[..read].copy_from_slice(&told.into[..read]);
        Ok(read)
    }

    /// Whether it is still as it was, now that all is read.
    pub fn check(&mut self) -> Result<(), Fault> {
        self.ask(Ask::Check)?.result.map(|_| ())
    }

    /// Closes it until more is asked of it.
    pub fn rest(&mut self) {
        let _ = self.ask(Ask::Rest);
    }

    fn ask(&mut self, ask: Ask) -> Result<Told, Fault> {
        let sent = self.ask.as_ref().is_some_and(|to| to.send(ask).is_ok());
        self.wake.set();
        let told = sent.then(|| self.told.recv().ok()).flatten();
        let told = told.ok_or(Fault::Failed(Reason::Unreadable))?;
        self.changed |= told.changed;
        Ok(told)
    }
}

impl Drop for Source {
    /// The file is closed when this returns.
    fn drop(&mut self) {
        self.ask = None;
        self.wake.set();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The thread's side.
struct Holder {
    file: Surveyed,
    near: Arc<Near>,
    path: std::ffi::OsString,
    fetch: bool,
    /// It was seen to differ.
    changed: bool,
    /// It could be opened once.
    known: bool,
    piece: usize,
    /// Only while somebody who wants it would be heard.
    held: Option<Opened>,
    /// When somebody wanted it.
    wanted: Option<Instant>,
    departure: Option<Departure>,
}

impl Holder {
    fn new(file: Surveyed, fetch: bool, near: Arc<Near>) -> Holder {
        Holder {
            path: file.at.path(),
            piece: if file.network || fetch { START } else { LARGE },
            file,
            near,
            fetch,
            changed: false,
            known: false,
            held: None,
            wanted: None,
            departure: None,
        }
    }

    fn run(mut self, asked: &Receiver<Ask>, wake: &Event, tell: &Sender<Told>) {
        win::hurry();
        loop {
            wake.reset();
            let (result, into) = match asked.try_recv() {
                Ok(Ask::Read(offset, mut into)) => (self.read(offset, &mut into), into),
                Ok(Ask::Check) => (self.check().map(|()| 0), Vec::new()),
                Ok(Ask::Rest) => {
                    self.near.forget();
                    self.let_go();
                    (Ok(0), Vec::new())
                }
                Err(TryRecvError::Empty) => {
                    self.wait(wake);
                    continue;
                }
                Err(TryRecvError::Disconnected) => return,
            };
            let changed = self.changed;
            let told = Told {
                result,
                into,
                changed,
            };
            if tell.send(told).is_err() {
                return;
            }
        }
    }

    /// Until something is asked. Whoever wants the file meanwhile gets it.
    fn wait(&mut self, wake: &Event) {
        let mut events = vec![wake];
        if let Some(held) = &self.held {
            events.extend(held.wanted());
            events.extend(self.departure.as_ref().map(Departure::leaving));
        }
        if Event::any(&events) != 0 {
            self.near.forget();
            self.let_go();
            self.wanted = Some(Instant::now());
        }
    }

    fn read(&mut self, offset: u64, into: &mut [u8]) -> Result<usize, Fault> {
        let left = self.file.facts.size.saturating_sub(offset);
        let most = into
            .len()
            .min(self.piece)
            .min(usize::try_from(left).unwrap_or(usize::MAX));
        if most == 0 {
            return Ok(0);
        }
        let (began, mut wanted) = (Instant::now(), 0);
        let read = loop {
            let file = self.open(wanted < WANTED)?;
            let leaving = self.departure.as_ref().map(Departure::leaving);
            let piece = file.read(offset, &mut into[..most], leaving);
            if matches!(piece, Ok(Piece::Read(_))) && file.wanted().is_some() {
                self.held = Some(file);
            } else {
                drop(file);
                self.let_go();
            }
            if !matches!(piece, Ok(Piece::Read(_))) {
                self.near.forget();
            }
            match piece {
                Ok(Piece::Read(n)) => break n,
                Ok(Piece::Wanted) => {
                    wanted += 1;
                    self.wanted = Some(Instant::now());
                }
                Ok(Piece::Leaving) => {}
                Err(error) => return Err(survey::why(&self.file.at, error).into()),
            }
        };
        if self.file.network || self.fetch {
            self.piece = next_piece(self.piece, began.elapsed());
        }
        Ok(read)
    }

    /// Of one that is held only what it is now: whether another one has its name is seen by [`crate::watch`], at once.
    fn check(&mut self) -> Result<(), Fault> {
        let file = self.open(true)?;
        drop(file);
        self.let_go();
        Ok(())
    }

    fn let_go(&mut self) {
        self.held = None;
        if let Some(departure) = &self.departure {
            departure.release();
        }
    }

    /// The file as it is held, or else opened again.
    fn open(&mut self, guarded: bool) -> Result<Opened, Fault> {
        if let Some(file) = self.held.take().filter(|_| guarded) {
            let fault = match self.look(&file) {
                Ok(()) => return Ok(file),
                Err(fault) => fault,
            };
            drop(file);
            self.let_go();
            // One that is deleted may be there anew: that is for the next look at its name.
            if fault != Fault::Failed(Reason::NotFound) {
                return Err(fault);
            }
        }
        if let Some(wanted) = self.wanted.take() {
            std::thread::sleep(LOOK.saturating_sub(wanted.elapsed()));
        }
        let since = Instant::now();
        loop {
            if self.departure.as_ref().is_some_and(|d| !d.hold()) {
                return Err(Reason::Disconnected.into());
            }
            let error = match self.try_open(guarded) {
                Ok(file) => return Ok(file),
                Err(fault) => fault,
            };
            self.let_go();
            let passing = matches!(
                error,
                Fault::Failed(Reason::InUse | Reason::NotFound | Reason::NoPermission)
            );
            // The first time what is said counts: the person waits for it.
            if !self.known || !passing || since.elapsed() >= SETTLE {
                return Err(error);
            }
            std::thread::sleep(LOOK);
        }
    }

    fn try_open(&mut self, guarded: bool) -> Result<Opened, Fault> {
        let network = self.file.network;
        let file = if self.file.straight {
            beside::open(&self.file.at, guarded)
        } else {
            win::open_to_read(&self.path, !self.file.reparse, guarded && !network, network)
        };
        let file = file.map_err(|error| match error {
            // There was none when it was found.
            win::LINK_ON_THE_WAY => Fault::Replaced,
            error => Fault::Failed(survey::why(&self.file.at, error)),
        })?;
        self.look(&file)?;
        if !self.known {
            self.known = true;
            if !network {
                self.departure = Departure::hear(&file);
            }
        }
        Ok(file)
    }

    /// Whether what is open is the file that was chosen, and as it was.
    fn look(&mut self, file: &Opened) -> Result<(), Fault> {
        let now = file.facts(self.file.network);
        let now = now.map_err(|error| Fault::Failed(survey::why(&self.file.at, error)))?;
        if now.going {
            return Err(Reason::NotFound.into());
        }
        if file.is_link() || !same_file(&self.file.facts, &now) {
            return Err(Fault::Replaced);
        }
        if !self.fetch && win::is_online(now.attributes) {
            return Err(Fault::Online);
        }
        if differs(&self.file.facts, &now) {
            self.changed = true;
            self.near.forget();
        }
        Ok(())
    }
}

pub(crate) fn same_file(was: &Facts, now: &Facts) -> bool {
    match (was.id, now.id) {
        (Some(was), Some(now)) => was == now,
        _ => was.created == now.created,
    }
}

pub(crate) fn differs(was: &Facts, now: &Facts) -> bool {
    (was.size, was.modified) != (now.size, now.modified)
}

fn next_piece(piece: usize, took: Duration) -> usize {
    if took > PIECE * 2 {
        (piece / 2).max(SMALL)
    } else if took < PIECE / 2 {
        (piece * 2).min(LARGE)
    } else {
        piece
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_go_by_how_fast_they_come() {
        let (fast, slow) = (Duration::from_millis(5), Duration::from_secs(7));
        let mut piece = START;
        for _ in 0..20 {
            piece = next_piece(piece, fast);
        }
        assert_eq!(piece, LARGE);
        assert_eq!(next_piece(piece, PIECE), LARGE);
        for _ in 0..20 {
            piece = next_piece(piece, slow);
        }
        assert_eq!(piece, SMALL);
    }

    #[test]
    fn a_file_is_known_by_its_number_or_else_by_when_it_was_made() {
        let facts = |id, created| Facts {
            id,
            created,
            ..Facts::default()
        };
        let one = facts(Some((1, 5)), 7);
        assert!(same_file(&one, &facts(Some((1, 5)), 8)));
        assert!(!same_file(&one, &facts(Some((1, 6)), 7)));
        assert!(same_file(&facts(None, 7), &facts(None, 7)));
        assert!(!same_file(&facts(None, 7), &facts(None, 8)));
    }
}
