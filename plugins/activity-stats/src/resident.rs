//! The process FinalTools starts. It is the only one that decides what is recorded and that writes it, and it draws nothing
//! but an icon: when the person wants the window, it starts the program once more for that ([`crate::app`]), and when that is
//! closed it goes on with the icon, if the person has agreed to be recorded.
//!
//! [`life`] decides, [`tray`] is what is asked of Windows, and [`child`] is the other process.

pub mod book;
mod child;
pub mod life;
#[allow(unsafe_code)]
mod tray;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ft_plugin_guest::Remote;

use crate::between::{Hello, ToWindow};
use crate::diagnostics::{self, note, Event as Noted};
use crate::disk::Folder;
use crate::input::ears::Ears;
use crate::stats::when::Clocks;
use crate::status::{Problem, Span, State};
use crate::store::{Job, Keeper, Kept, Read};
use crate::{system, words};
use book::{Ask, Books, Say, Time, Times};
use child::Child;
use life::{Event, Face, Hands, Life, Notice};
use tray::{Heard, Tray};

pub use tray::{CLASS, ICON};

/// How long the last that is written may take, of the two seconds FinalTools gives for the end.
const LAST: Duration = Duration::from_millis(400);

/// As Windows has it.
#[derive(Clone, Copy)]
struct Windows;

impl Time for Windows {
    fn now(&self) -> Times {
        let (on, awake) = system::on_and_awake();
        let shown = crate::time::now();
        Times {
            clocks: Clocks { shown, on },
            awake,
        }
    }

    fn local(&self, at: i64) -> i64 {
        system::local(at)
    }
}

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
    /// The file that says that the person has answered since the plug-in was installed.
    pub mark: PathBuf,
    pub kept: Kept,
    pub login: Option<String>,
    pub way: Way,
    pub events: Receiver<Event>,
    /// Without a window, as FinalTools started it with itself.
    pub is_kept: bool,
}

/// Until the program ends.
pub fn run(start: Start) {
    let Some(tray) = Tray::new() else {
        return system::explain(&words::NAME.text(), &words::NO_WINDOW.text());
    };
    start.way.window.store(tray.number(), Ordering::Release);
    note(Noted::Started(start.is_kept));
    let to = start.way.clone();
    // Where that cannot be read, what is left in the folder says it.
    let had = match &start.kept.consent {
        Read::Value(of) => of.had_stats,
        Read::None | Read::Unread => false,
    };
    let books = Books::start(start.folder.clone(), Windows, had, move |say| {
        to.send(match say {
            Say::Stats(stats, since) => Event::Stats(stats, since),
            Say::Today(today) => Event::Today(today),
            Say::Finished(lost) => Event::Finished(lost),
        });
    });
    let to = start.way.clone();
    let own = books.clone();
    let pass = move |news, at| own.ask_of(Ask::News(Box::new(news)), at);
    let ears = Ears::start(Windows, pass, move |deaf| to.send(Event::Deaf(deaf)));
    let to = start.way.clone();
    let keeper = Keeper::start(start.folder, start.mark, move |file, number, done| {
        if let Err(why) = done {
            note(Noted::NotWritten(file as u32, why.code()));
        }
        to.send(Event::Written(file, number, done));
    });
    let stays = start.remote.stays();
    let machine = Machine {
        tray,
        child: None,
        way: start.way.clone(),
        remote: start.remote,
        keeper: keeper.clone(),
        books: books.clone(),
        ears: ears.clone(),
    };
    let broke_off = start.kept.broke_off();
    let at = Instant::now();
    let life = Life::new(machine, start.kept, stays, start.login, start.is_kept, at);
    if broke_off {
        note(Noted::EndedBadlyBefore);
    }
    #[cfg(feature = "trial")]
    crate::trial::watch(books.clone());
    let run = Rc::new(Run {
        life: RefCell::new(life),
        events: start.events,
        way: start.way,
        keeper,
        books,
        ears,
        noted: RefCell::default(),
    });
    let own = run.clone();
    tray::listen(Rc::new(move |heard| own.hear(heard)));
    // What came before there was a window to be woken by.
    run.goes_on();
    tray::pump();
    let lost = run.all_saved();
    run.life.borrow_mut().lost(lost.0, lost.1);
    run.keeper.finish(LAST);
    note(Noted::Ended);
    diagnostics::finish(Duration::from_millis(200));
}

struct Run {
    life: RefCell<Life<Machine>>,
    events: Receiver<Event>,
    way: Way,
    keeper: Keeper,
    books: Books,
    ears: Ears,
    /// What the log has of how things are.
    noted: RefCell<(Option<State>, Vec<Problem>)>,
}

impl Run {
    /// All that was counted until now. What of it is not saved then, as far as is known, and what did not even come there.
    fn all_saved(&self) -> (Option<Option<Span>>, Option<Span>) {
        let late = self.ears.finish().map(|since| {
            // The clock may have been set back since.
            let now = crate::time::now();
            (life::minute(since.min(now)), life::minute(since.max(now)))
        });
        (self.books.finish(LAST), late)
    }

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
            Heard::Session(ends) => {
                // It is not said that it ended as it should before what it has is saved.
                let lost = ends.then(|| self.all_saved());
                if let Ok(mut life) = self.life.try_borrow_mut() {
                    if let Some((lost, late)) = lost {
                        life.lost(lost, late);
                    }
                    life.session(ends);
                }
                // The process may be gone as soon as this returns (AS-EDGE-108).
                if ends {
                    self.keeper.finish(LAST);
                    note(Noted::Ended);
                    diagnostics::finish(Duration::from_millis(200));
                }
            }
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
        self.notes(&life);
        let due = life
            .due()
            .map(|due| due.saturating_duration_since(Instant::now()));
        match life.is_over() {
            true => life.hands.tray.ends(),
            false => life.hands.tray.wakes_in(due),
        }
    }

    fn notes(&self, life: &Life<Machine>) {
        let (state, problems) = &mut *self.noted.borrow_mut();
        let now = life.now();
        if state.replace(now.state) != Some(now.state) {
            note(Noted::State(now.state as u32));
        }
        for problem in Problem::ALL {
            let is = now.problems.contains(&problem);
            if is != problems.contains(&problem) {
                note(Noted::Problem(problem.code(), is));
            }
        }
        problems.clone_from(&now.problems);
    }
}

/// Windows, FinalTools and the window's process.
struct Machine {
    tray: Tray,
    child: Option<Child>,
    way: Way,
    remote: Remote,
    keeper: Keeper,
    books: Books,
    ears: Ears,
}

impl Hands for Machine {
    fn starts(&mut self, number: u64, hello: Hello) -> bool {
        if !hello.behind {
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
                // On a thread of its own: it records on meanwhile.
                std::thread::spawn(|| {
                    system::explain(&words::NAME.text(), &words::NO_WINDOW.text())
                });
                false
            }
        }
    }

    fn says(&mut self, what: ToWindow) {
        if let Some(child) = &self.child {
            if matches!(what, ToWindow::Show(_)) {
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

    fn icon(&mut self, face: Option<Face>) -> bool {
        #[cfg(feature = "trial")]
        if crate::trial::wants("icon-fails") && face.is_some() {
            self.tray.icon(None);
            return false;
        }
        let done = self.tray.icon(face);
        #[cfg(feature = "trial")]
        let done = done || crate::trial::wants("icon-there");
        #[cfg(feature = "trial")]
        crate::trial::say("icon.txt", &format!("{face:?} {done}"));
        done
    }

    fn tells(&mut self, notice: Notice) -> bool {
        #[cfg(feature = "trial")]
        crate::trial::say("told.txt", &format!("{notice:?}"));
        let (title, what) = match notice {
            Notice::GoesOn => (words::GOES_ON.text(), words::GOES_ON_WHAT.text()),
            Notice::Problem(problem) => (words::of(problem)[0].text(), words::OPEN_TO_SEE.text()),
        };
        let done = self.tray.tells(&title, &what);
        #[cfg(feature = "trial")]
        let done = done || crate::trial::wants("icon-there");
        done
    }

    fn writes(&mut self, job: Job) {
        self.keeper.write(job);
    }

    fn books(&mut self, ask: Ask) {
        match ask {
            // What was counted before it stops comes there with the time when it was, and is recorded however late that is.
            // What was done after the same moment is not.
            Ask::Records(false) => {
                let at = self.ears.stops();
                self.books.ask_of(ask, at);
            }
            Ask::Records(true) => {
                self.books.ask(ask);
                self.ears.starts();
            }
            // All that was counted has to be there first. Where nothing more can come, what is there is saved.
            Ask::Finish => {
                let books = self.books.clone();
                if !self.ears.then(move || books.ask(Ask::Finish)) {
                    self.books.ask(Ask::Finish);
                }
            }
            _ => self.books.ask(ask),
        }
    }

    fn shows(&mut self, is: bool) {
        self.books.ask(Ask::Today(is));
    }

    fn clock(&self) -> i64 {
        crate::time::now()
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
