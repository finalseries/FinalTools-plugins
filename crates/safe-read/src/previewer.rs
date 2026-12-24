//! The [`Session`] put to work: a thread of its own that starts and ends the workers, reads what they say, and watches the
//! clock and their memory. Whoever asks something of it does not wait, and what is asked last is done first. Nor does the
//! thread itself wait for a worker to start, which a virus scanner may make long.

use std::io;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use ft_plugin_core::process::{read_frame, write_frame};
use ft_plugin_core::wire;

use crate::problems::Log;
use crate::session::{Effect, Look, Selected, Session};
use crate::view::View;
use crate::watch::Watch;
use crate::win::{self, Job};
use crate::worker::{path_to_bytes, Order, Said};

/// Between two looks at the worker's memory.
const MEASURE: Duration = Duration::from_millis(100);
/// What a worker may reserve. Decoders reserve much that they never use, so this is far above the budget: it only stops
/// one gone wild before the next look.
const RESERVED: usize = 2 << 30;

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
    Select(Selected),
    Begin { fetch: bool },
    Close,
    End,
    Started(io::Result<Worker>),
    Worker(u64, Heard),
    Looked(u64, Look),
}

enum Heard {
    Said(Said, Vec<u8>),
    Gone,
}

/// One preview: at most one file at a time. Dropping it ends everything it started.
pub struct Previewer {
    tell: Sender<Told>,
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
        Ok(Previewer { tell, thread })
    }

    /// Shows this in place of what was shown.
    pub fn select(&self, chosen: Selected) {
        let _ = self.tell.send(Told::Select(chosen));
    }

    /// The same once more, as it is now.
    pub fn reload(&self) {
        let _ = self.tell.send(Told::Begin { fetch: false });
    }

    /// Has the file that is online only brought here, and shows it.
    pub fn fetch(&self) {
        let _ = self.tell.send(Told::Begin { fetch: true });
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
    input: ChildStdin,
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
    /// What the worker that starts now is for, if it is for a file already.
    order: Option<(u64, Vec<u8>)>,
    starting: bool,
    workers: u64,
    watch: Option<Watch>,
    open: bool,
}

impl<S: FnMut(View)> Driver<S> {
    fn new(config: Config, tell: Sender<Told>, show: S) -> Driver<S> {
        Driver {
            session: Session::new(config.budget),
            log: config.problems.clone().map(Log::new),
            config,
            tell,
            show,
            worker: None,
            spare: None,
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
            let is_choice = |t: &Told| matches!(t, Told::Select(_) | Told::Close | Told::End);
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
            if now >= measured + MEASURE {
                measured = now;
                self.measure(now);
            }
            let effects = self.session.tick(Instant::now());
            self.act(effects);
            let ahead = self.open && self.config.ahead && self.spare.is_none();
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
        let wait = match (&self.worker, due) {
            (Some(_), due) => due.map_or(MEASURE, |due| due.min(MEASURE)),
            (None, Some(due)) => due,
            (None, None) => return told.recv().map(Some).map_err(Into::into),
        };
        told.recv_timeout(wait).map(Some)
    }

    /// False at the end.
    fn take(&mut self, told: Told) -> bool {
        let now = Instant::now();
        let effects = match told {
            Told::Select(chosen) => {
                self.open = true;
                self.session.select(chosen, now)
            }
            Told::Begin { fetch } => self.session.begin(fetch, now),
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
            Told::Worker(number, heard) => match (&self.worker, heard) {
                (Some((run, worker)), Heard::Said(said, payload)) if worker.number == number => {
                    self.session.said(*run, said, &payload, now)
                }
                (Some((run, worker)), Heard::Gone) if worker.number == number => {
                    self.session.broke(*run, now)
                }
                (_, Heard::Gone) if self.spare.as_ref().is_some_and(|w| w.number == number) => {
                    self.spare = None;
                    Vec::new()
                }
                _ => Vec::new(),
            },
            Told::Looked(run, look) => self.session.looked(run, look, now),
        };
        self.act(effects);
        true
    }

    fn act(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Show(view) => (self.show)(view),
                Effect::Stop => (self.worker, self.order) = (None, None),
                Effect::Start { run, path, fetch } => {
                    let frame = wire::encode(&Order { fetch }, &path_to_bytes(&path));
                    match self.spare.take() {
                        Some(worker) => self.order(worker, run, frame),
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
                Effect::Log(problem) => {
                    if let Some(log) = &self.log {
                        log.add(&problem);
                    }
                }
            }
        }
    }

    /// Has `worker` read a file. One that was ended meanwhile does not take it, and another one is started.
    fn order(&mut self, mut worker: Worker, run: u64, frame: Vec<u8>) {
        match write_frame(&mut worker.input, &frame) {
            Ok(()) => self.worker = Some((run, worker)),
            Err(_) => self.order = Some((run, frame)),
        }
    }

    fn started(&mut self, worker: io::Result<Worker>, now: Instant) -> Vec<Effect> {
        match (worker, self.order.take()) {
            (Ok(mut worker), Some((run, frame))) => {
                if write_frame(&mut worker.input, &frame).is_err() {
                    return self.session.broke(run, now);
                }
                self.worker = Some((run, worker));
            }
            (Err(_), Some((run, _))) => return self.session.broke(run, now),
            (Ok(worker), None) if self.open && self.config.ahead => self.spare = Some(worker),
            // Closed since. One that cannot be started is tried again for the next file.
            (Ok(_), None) => {}
            (Err(_), None) => self.config.ahead = false,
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
        self.starting = thread.spawn(start).is_ok();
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

fn spawn(config: &Config, number: u64, tell: &Sender<Told>) -> io::Result<Worker> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut process = Command::new(&config.worker)
        .args(&config.arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    // It does nothing before it is told what, which is when it is in its job.
    let job = Job::around(&process, RESERVED).inspect_err(|_| {
        let _ = process.kill();
    })?;
    let pipes = process.stdin.take().zip(process.stdout.take());
    let (input, mut output) = pipes.ok_or(io::ErrorKind::BrokenPipe)?;
    let tell = tell.clone();
    let hear = move || {
        while let Ok(Some(frame)) = read_frame(&mut output) {
            // What it says counts no more than what a file says: one word that is none, and it is done.
            let Ok((said, payload)) = wire::decode::<Said>(&frame) else {
                break;
            };
            let heard = Heard::Said(said, payload.to_vec());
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
    let thread = std::thread::Builder::new().name("worker-reader".into());
    thread.spawn(hear)?;
    Ok(worker)
}
