//! The [`Session`] put to work: a thread of its own that starts and ends the workers, reads what they say, and watches the
//! clock and their memory. Whoever asks something of it does not wait, and what is asked last is done first. Nor does the
//! thread itself wait for a worker to start, which a virus scanner may make long.

use std::io::{self, Read};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ft_plugin_core::process::{write_frame, MAX_FRAME};
use ft_plugin_core::wire;

use crate::book::Ask;
use crate::play;
use crate::problems::Log;
use crate::session::{Effect, Look, Selected, Session};
use crate::view::View;
use crate::watch::Watch;
use crate::win::{self, Job};
use crate::worker::{path_to_bytes, End, Order, Said, MAX_PART};

/// Between two looks at the worker's memory.
const MEASURE: Duration = Duration::from_millis(100);
/// And if it may grow fast.
const OFTEN: Duration = Duration::from_millis(10);
/// What a worker may reserve. Decoders reserve much that they never use, so this is far above the budget: it only stops
/// one gone wild before the next look.
const RESERVED: usize = 2 << 30;
/// How much of what it says may be on its way. What moves is several megabytes a picture, thirty times a second.
const ROOM: u32 = 1 << 20;

#[derive(Clone, Debug)]
pub struct Config {
    /// The program that calls [`crate::worker::run`], and what it is told to do so.
    pub worker: PathBuf,
    pub arguments: Vec<String>,
    /// Where problems are written down. No log without it.
    pub problems: Option<PathBuf>,
    /// The most memory a worker and what it made may take together, in bytes.
    pub budget: u64,
    /// Keep one worker started and waiting while a preview is open, for the next file. It has seen no file, and each still
    /// reads one alone.
    pub ahead: bool,
}

impl Config {
    pub fn new(worker: impl Into<PathBuf>) -> Config {
        Config {
            worker: worker.into(),
            arguments: Vec::new(),
            problems: None,
            budget: 256 << 20,
            ahead: true,
        }
    }
}

enum Told {
    Select(u64, Selected),
    Again {
        choice: u64,
        fetch: bool,
    },
    Close,
    End,
    Started(io::Result<Worker>),
    Worker(u64, Heard),
    Looked(u64, Look),
    /// More pictures are asked for, in this run.
    Next(u64, u32),
    /// What plays in this run is told to do this.
    Play(u64, play::Command),
    /// And something else of a file that is read as it is looked at.
    Want(u64),
}

enum Heard {
    Said(Said, Payload),
    Gone,
}

/// What a worker may have said that nobody has taken yet, in bytes. After that it waits.
const UNHEARD: usize = 8 << 20;

/// The bytes that are on their way from one worker to the [`Session`].
#[derive(Default)]
struct Way {
    bytes: Mutex<usize>,
    less: Condvar,
}

/// Counted as on its way until it is dropped.
struct Payload {
    bytes: Vec<u8>,
    way: Arc<Way>,
}

impl Payload {
    /// Waits until there is room. One that is too long for that alone comes when nothing else is on its way.
    fn new(bytes: &[u8], way: &Arc<Way>) -> Payload {
        let on = way.bytes.lock().unwrap_or_else(PoisonError::into_inner);
        let full = |on: &mut usize| *on > 0 && *on + bytes.len() > UNHEARD;
        let mut on = way
            .less
            .wait_while(on, full)
            .unwrap_or_else(PoisonError::into_inner);
        *on += bytes.len();
        Payload {
            bytes: bytes.to_vec(),
            way: way.clone(),
        }
    }
}

impl Drop for Payload {
    fn drop(&mut self) {
        let mut on = self
            .way
            .bytes
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *on -= self.bytes.len();
        self.way.less.notify_all();
    }
}

/// One preview: at most one file at a time. Dropping it ends everything it started.
pub struct Previewer {
    tell: Sender<Told>,
    choices: AtomicU64,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Previewer {
    /// `show` is called on a thread of this one's, with every change of what is to be seen.
    pub fn start(config: Config, show: impl FnMut(View) + Send + 'static) -> io::Result<Previewer> {
        let (tell, told) = channel();
        let to = tell.clone();
        let thread = std::thread::Builder::new()
            .name("previewer".into())
            .spawn(move || Driver::new(config, to, show).run(&told))?;
        let thread = Some(thread);
        Ok(Previewer {
            tell,
            choices: AtomicU64::new(0),
            thread,
        })
    }

    /// Shows this in place of what was shown. Its number is in every [`View`] of it.
    pub fn select(&self, chosen: Selected) -> u64 {
        let choice = self.choices.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = self.tell.send(Told::Select(choice, chosen));
        choice
    }

    /// The same once more, as it is now. Nothing if `choice` is not what is shown any more.
    pub fn reload(&self, choice: u64) {
        let fetch = false;
        let _ = self.tell.send(Told::Again { choice, fetch });
    }

    /// Has the file that is online only brought here, and shows it. Only that one: the person agreed to no other.
    pub fn fetch(&self, choice: u64) {
        let fetch = true;
        let _ = self.tell.send(Told::Again { choice, fetch });
    }

    /// Nothing is shown any more, and nothing kept.
    pub fn close(&self) {
        let _ = self.tell.send(Told::Close);
    }
}

impl Drop for Previewer {
    fn drop(&mut self) {
        let _ = self.tell.send(Told::End);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Worker {
    number: u64,
    process: Child,
    job: Job,
    /// To the thread that writes to it: one that does not read keeps that thread waiting, and nobody else.
    input: Sender<Ask>,
}

impl Drop for Worker {
    /// Not waited for: what it waits for may keep Windows from ending it for a while.
    fn drop(&mut self) {
        self.job.end();
    }
}

struct Driver<S> {
    config: Config,
    tell: Sender<Told>,
    show: S,
    session: Session,
    log: Option<Log>,
    /// At work for run `.0` of the session's.
    worker: Option<(u64, Worker)>,
    spare: Option<Worker>,
    /// Whether to keep a spare one. Not after one that ended by itself, until the next file.
    ahead: bool,
    /// What a spare one was told to do and has not answered: if it had ended by then, another one is to do it.
    unsaid: Option<Vec<u8>>,
    /// What the worker that starts now is for, if it is for a file already.
    order: Option<(u64, Vec<u8>)>,
    starting: bool,
    workers: u64,
    watch: Option<Watch>,
    open: bool,
}

impl<S: FnMut(View)> Driver<S> {
    fn new(config: Config, tell: Sender<Told>, show: S) -> Driver<S> {
        let next = tell.clone();
        let other = tell.clone();
        let want = move |run| {
            let _ = other.send(Told::Want(run));
        };
        let ask = move |run, more| {
            let _ = next.send(Told::Next(run, more));
        };
        let to = tell.clone();
        let tell_it = move |run, command| {
            let _ = to.send(Told::Play(run, command));
        };
        Driver {
            session: Session::new(
                config.budget,
                Arc::new(ask),
                Arc::new(tell_it),
                Arc::new(want),
            ),
            log: config.problems.clone().map(Log::new),
            config,
            tell,
            show,
            worker: None,
            spare: None,
            ahead: false,
            unsaid: None,
            order: None,
            starting: false,
            workers: 0,
            watch: None,
            open: false,
        }
    }

    fn run(mut self, told: &Receiver<Told>) {
        let mut measured = Instant::now();
        loop {
            let first = match self.next(told) {
                Ok(first) => first,
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            // Of several files chosen meanwhile only the last is looked at, and nothing said of those before it.
            let mut all: Vec<Told> = first.into_iter().chain(told.try_iter()).collect();
            let is_choice = |t: &Told| matches!(t, Told::Select(..) | Told::Close | Told::End);
            if let Some(last) = all.iter().rposition(is_choice) {
                let mut at = 0..;
                all.retain(|t| at.next() >= Some(last) || matches!(t, Told::Started(_)));
            }
            for told in all {
                if !self.take(told) {
                    return;
                }
            }
            let now = Instant::now();
            if now >= measured + self.between() {
                measured = now;
                self.measure(now);
            }
            let effects = self.session.tick(Instant::now());
            self.act(effects);
            let ahead = self.open && self.ahead && self.spare.is_none();
            if (ahead || self.order.is_some()) && !self.starting {
                self.start();
            }
        }
    }

    fn next(&self, told: &Receiver<Told>) -> Result<Option<Told>, RecvTimeoutError> {
        let now = Instant::now();
        let due = self
            .session
            .due()
            .map(|due| due.saturating_duration_since(now));
        // One that rests makes nothing, and nor does whoever looks after it.
        let works = self.worker.is_some() && self.session.is_busy();
        let wait = match (works, due) {
            (true, due) => due.map_or(self.between(), |due| due.min(self.between())),
            (false, Some(due)) => due,
            (false, None) => return told.recv().map(Some).map_err(Into::into),
        };
        told.recv_timeout(wait).map(Some)
    }

    fn between(&self) -> Duration {
        if self.session.grows() {
            OFTEN
        } else {
            MEASURE
        }
    }

    /// False at the end.
    fn take(&mut self, told: Told) -> bool {
        let now = Instant::now();
        let effects = match told {
            Told::Select(choice, chosen) => {
                (self.open, self.ahead) = (true, self.config.ahead);
                self.session.select(choice, chosen, now)
            }
            Told::Again { choice, fetch } => self.session.again(choice, fetch, now),
            Told::Close => {
                self.open = false;
                self.spare = None;
                self.session.close()
            }
            Told::End => return false,
            Told::Started(worker) => {
                self.starting = false;
                self.started(worker, now)
            }
            Told::Worker(number, heard) => self.heard(number, heard, now),
            Told::Looked(run, look) => self.session.looked(run, look, now),
            Told::Next(run, more) => self.session.next(run, more, now),
            Told::Play(run, command) => self.session.tell(run, command, now),
            Told::Want(run) => self.session.want(run, now),
        };
        self.act(effects);
        true
    }

    fn heard(&mut self, number: u64, heard: Heard, now: Instant) -> Vec<Effect> {
        if self.spare.as_ref().is_some_and(|w| w.number == number) {
            // It has nothing to say yet, so it is gone, and the next one may be as soon.
            (self.spare, self.ahead) = (None, false);
            return Vec::new();
        }
        let of = |(_, worker): &&(u64, Worker)| worker.number == number;
        let Some(&(run, ref worker)) = self.worker.as_ref().filter(of) else {
            return Vec::new();
        };
        if let Heard::Said(Said::End(End::Plays { picture, .. }), _) = &heard {
            let picture = picture.and_then(|number| win::take(&worker.process, number));
            self.session.picture = picture;
        }
        match (heard, self.unsaid.take()) {
            (Heard::Said(said, payload), _) => self.session.said(run, said, &payload.bytes, now),
            (Heard::Gone, Some(frame)) => {
                (self.worker, self.order) = (None, Some((run, frame)));
                Vec::new()
            }
            (Heard::Gone, None) => self.session.broke(run, now),
        }
    }

    fn act(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Show(view) => (self.show)(view),
                Effect::Stop => {
                    (self.worker, self.order, self.unsaid) = (None, None, None);
                }
                Effect::Start { run, path, order } => {
                    let frame = wire::encode(&order, &path_to_bytes(&path));
                    match self.spare.take() {
                        Some(worker) => {
                            let _ = worker.input.send(frame.clone().into());
                            (self.worker, self.unsaid) = (Some((run, worker)), Some(frame));
                        }
                        None => self.order = Some((run, frame)),
                    }
                }
                Effect::Watch { run, path, mark } => {
                    let tell = self.tell.clone();
                    let tell = move |look| {
                        let _ = tell.send(Told::Looked(run, look));
                    };
                    self.watch = Watch::start(path, mark, tell).ok();
                }
                Effect::Unwatch => self.watch = None,
                Effect::Next(more) => {
                    if let Some((_, worker)) = &self.worker {
                        let _ = worker
                            .input
                            .send(wire::encode(&Order::Next(more), &[]).into());
                    }
                }
                Effect::Want(is_new) => {
                    if let Some((_, worker)) = &self.worker {
                        let asks = Ask::from(self.session.wanted(is_new));
                        let _ = worker
                            .input
                            .send(wire::encode(&Order::Want, asks.bytes()).into());
                    }
                }
                Effect::Play(command) => {
                    if let Some((_, worker)) = &self.worker {
                        let _ = worker
                            .input
                            .send(wire::encode(&Order::Play(command), &[]).into());
                    }
                }
                Effect::Log(problem) => {
                    if let Some(log) = &self.log {
                        log.add(&problem);
                    }
                }
            }
        }
    }

    fn started(&mut self, worker: io::Result<Worker>, now: Instant) -> Vec<Effect> {
        match (worker, self.order.take()) {
            (Ok(worker), Some((run, frame))) => {
                let _ = worker.input.send(frame.into());
                self.worker = Some((run, worker));
            }
            (Err(_), Some((run, _))) => return self.session.broke(run, now),
            (Ok(worker), None) if self.open && self.ahead => self.spare = Some(worker),
            // Closed since.
            (Ok(_), None) => {}
            (Err(_), None) => self.ahead = false,
        }
        Vec::new()
    }

    fn start(&mut self) {
        self.workers += 1;
        let (config, tell, number) = (self.config.clone(), self.tell.clone(), self.workers);
        let start = move || {
            let worker = spawn(&config, number, &tell);
            let _ = tell.send(Told::Started(worker));
        };
        let thread = std::thread::Builder::new().name("worker-starter".into());
        self.starter(thread.spawn(start).map(drop));
    }

    fn starter(&mut self, result: io::Result<()>) {
        match result {
            Ok(()) => self.starting = true,
            Err(error) => {
                self.take(Told::Started(Err(error)));
            }
        }
    }

    fn measure(&mut self, now: Instant) {
        let Some((run, worker)) = &self.worker else {
            return;
        };
        if let Some(memory) = win::private_memory(&worker.process) {
            let effects = self.session.uses(*run, memory, now);
            self.act(effects);
        }
    }
}

/// As `ft_plugin_core::process::read_frame`, but the room for a part is there from the first. That is little enough to give
/// to whatever says it is so long. Nor is any of it left where there was less room.
pub(crate) fn read_frame(from: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut head = [0; 4];
    if from.read(&mut head[..1])? == 0 {
        return Ok(None);
    }
    from.read_exact(&mut head[1..])?;
    let length = u32::from_le_bytes(head) as usize;
    if length > MAX_FRAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut frame = Vec::with_capacity(length.min(MAX_PART + 1_024));
    from.take(length as u64).read_to_end(&mut frame)?;
    if frame.len() != length {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(Some(frame))
}

fn spawn(config: &Config, number: u64, tell: &Sender<Told>) -> io::Result<Worker> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let (output, end) = win::pipe(ROOM)?;
    let mut process = Command::new(&config.worker)
        .args(&config.arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::from(end))
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    // It does nothing before it is told what, which is when it is in its job.
    let job = Job::around(&process, RESERVED).inspect_err(|_| {
        let _ = process.kill();
    })?;
    let mut pipe = process.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
    let mut output = std::fs::File::from(output);
    let (input, orders) = channel::<Ask>();
    let gone = tell.clone();
    let write = move || {
        // The pipe is open until the worker is dropped: it ends when that closes.
        while let Ok(frame) = orders.recv() {
            if write_frame(&mut pipe, frame.bytes()).is_err() {
                let _ = gone.send(Told::Worker(number, Heard::Gone));
            }
        }
    };
    let (tell, way) = (tell.clone(), Arc::default());
    let hear = move || {
        while let Ok(Some(frame)) = read_frame(&mut output) {
            // What it says counts no more than what a file says: one word that is none, and it is done.
            let Ok((said, payload)) = wire::decode::<Said>(&frame) else {
                break;
            };
            let heard = Heard::Said(said, Payload::new(payload, &way));
            if tell.send(Told::Worker(number, heard)).is_err() {
                return;
            }
        }
        let _ = tell.send(Told::Worker(number, Heard::Gone));
    };
    let worker = Worker {
        number,
        process,
        job,
        input,
    };
    let thread = |name: &str| std::thread::Builder::new().name(name.into());
    thread("worker-writer").spawn(write)?;
    thread("worker-reader").spawn(hear)?;
    Ok(worker)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_starter_reports_the_file_and_stops_trying_for_a_spare() {
        let (tell, _told) = channel();
        let (show, shown) = channel();
        let mut driver = Driver::new(Config::new("unused"), tell, |view| show.send(view).unwrap());
        driver.take(Told::Select(1, Selected::File("a.txt".into())));
        assert!(matches!(
            shown.try_recv().unwrap().state,
            crate::State::Loading
        ));
        assert!(driver.order.is_some());
        driver.starter(Err(io::Error::other("no thread")));
        assert!(!driver.starting && driver.order.is_none());
        let crate::State::Card(card) = shown.try_recv().unwrap().state else {
            panic!("no failure card");
        };
        assert_eq!(
            card.why,
            Some(crate::Why::Failed(crate::Reason::Unreadable))
        );
        assert!(driver.ahead);
        driver.starter(Err(io::Error::other("no spare")));
        assert!(!driver.starting && !driver.ahead);
        assert!(shown.try_recv().is_err());
    }

    #[test]
    fn what_nobody_takes_does_not_pile_up() {
        let way = Arc::default();
        let part = vec![0; 3 << 20];
        let held = [Payload::new(&part, &way), Payload::new(&part, &way)];
        let (went, goes) = channel();
        let on = way.clone();
        std::thread::spawn(move || went.send(Payload::new(&part, &on)));
        assert!(goes.recv_timeout(Duration::from_millis(100)).is_err());
        drop(held);
        let last = goes.recv_timeout(Duration::from_secs(5)).unwrap();
        // One that is longer than all there may be is not stuck for good.
        drop(last);
        drop(Payload::new(&vec![0; UNHEARD + 1], &way));
        assert_eq!(*way.bytes.lock().unwrap(), 0);
    }
}
