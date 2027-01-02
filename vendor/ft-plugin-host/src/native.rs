//! A plug-in that is a process of its own (`docs/08-plugins/native.md`, sections 3 and 4). [`Host`] starts it, speaks
//! [`ft_plugin_core::process`] with it over its two pipes, and ends it; the `session` module below decides what its
//! messages come to.
//!
//! **Nothing here waits.** The program says what happened ([`Host::open`], [`Host::input`], an answer...), which is queued
//! and handed over one at a time as the plug-in gets done, and takes what came back with [`Host::next`] until there is
//! none. `wake` is called, on a thread of this module's or by [`Host::next`] itself, whenever there may be more;
//! [`Host::due`] says when to look again though nothing came. So a plug-in at work, or hung, holds up nobody, and is ended by dropping its host.
//!
//! **Three threads a plug-in:** one writes, one reads, one waits for the process to end. What was read and not yet taken
//! is bounded; past that the plug-in waits in its own write. That wait is the program's doing, so the plug-in's time does
//! not run during it: [`State::Starting`] and `handling` are on the reader's clock ([`Waiting::now`]).

mod session;

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ft_common::health::Has;
use ft_common::lang::Text;
use ft_plugin_core::process::{self, AskFrom, FromProcess, ToProcess, MAX_FRAME};
use ft_plugin_core::protocol::{self, AccountState, AppState, FileId, FileOutcome, HttpOutcome, PassOutcome, PictureId, RequestId, SaveOutcome, ToolOutcome, WriteOutcome};
use ft_plugin_core::settings::Value;
use ft_plugin_core::strip::Act;
use ft_plugin_core::ui::{Event, Tree};
use ft_plugin_core::{wire, API};
use ft_win_common::child::{self, Job, Process, Writer};
use ft_win_common::usage::{self, Member};

use crate::{Action, Dropped, Limits, Record};
pub use session::{MAX_PICTURES, MAX_WRITTEN};
use session::{Outgoing, Session};

/// How long a plug-in has to end after it was told to.
pub const QUIT_GRACE: Duration = Duration::from_secs(2);
/// Requests of one plug-in the program may be at work on, those answered but not handed over yet included.
pub const MAX_REQUESTS: usize = 256;
/// What the person did that may wait for the plug-in to get done; more is passed over.
const MAX_EVENTS: usize = 64;
/// Frames read and not taken yet; their bytes together are bounded by [`MAX_FRAME`].
const MAX_WAITING: usize = 64;
/// How long Windows has for a process that was ended, before the host says that it is not gone.
const LAST_WAIT: Duration = Duration::from_secs(5);
/// How long the reader has, on its clock, for what a process that ended left in the pipe.
const LAST_READ: Duration = Duration::from_secs(1);

/// A time to wait that is longer is this, so that when it is over can be told.
const LONGEST: Duration = Duration::from_secs(365 * 24 * 60 * 60);

/// What the person is told when something they typed or dropped is longer than a frame holds.
pub const TOO_LONG: Text = Text::new("内容过长，扩展没有收到，请减少后再试", "This text is too long for the extension. Shorten it and try again");

/// What to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    /// The program, an absolute path.
    pub exe: PathBuf,
    /// The plug-in's own folder, there already. The process works in it.
    pub data_dir: PathBuf,
    pub dark: bool,
    /// What the interface is in, as a tag: `en`.
    pub language: &'static str,
    /// Whether the program shows what the plug-in sends for its settings ([`Host::open_settings`]).
    pub settings: bool,
    /// Whether it is kept running, for a plug-in that may be ([`Host::stays`]). `None` for any other.
    pub stays: Option<bool>,
}

/// What [`Host::next`] gives.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// For the program to do, in order. It answers `Read`, `Write`, `Http`, `Save` and `Tool` with the number in
    /// the action.
    Action(Action),
    /// The plug-in is done with the last thing it was handed; everything it sent while at it came before this.
    Done,
    /// It was ended, for this, and Windows has not got rid of it after seconds: its files may still be in use. Nothing
    /// more comes but [`Step::Ended`], if it goes after all.
    NotGone(End),
    /// The last step. The process has ended.
    Ended(End),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    /// It was told to, with [`Host::quit`].
    Quit,
    /// On its own.
    Exited,
    /// It was ended for this.
    Fault(Fault),
}

/// Why a plug-in was ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Its output is not frames: a length over the limit.
    Stream,
    /// A frame the host could not read.
    Wire(wire::Error),
    /// It was built against this host API.
    Api(u32),
    /// Something before `Ready`, a second `Ready`, or a `Done` for nothing.
    Order,
    /// No `Ready` in [`Limits::time_to_start`].
    Start,
    /// Longer than [`Limits::time_per_message`] over one message.
    Time,
    /// A message that failed [`protocol::FromPlugin::check`].
    Message(protocol::Fault),
    /// A request number still open, used again.
    Request(RequestId),
    /// More than [`MAX_REQUESTS`] requests open.
    Requests,
    /// Too many pictures, or too many bytes of them.
    Pictures,
    /// A `Reveal` of a number that is not a file this plug-in wrote.
    Reveal(FileId),
    /// More than [`Limits::replies_per_message`] answers waiting to requests that could not be carried out.
    Replies,
}

enum State {
    /// Until `Ready`, and no longer than this on the reader's clock.
    Starting(Instant),
    Running,
    /// Told to end, and ended after this.
    Quitting(Instant),
    /// Ended; waiting to see it gone. After this, if it is still to come, that is said not to be so.
    Ending(End, Option<Instant>),
    Over,
}

/// Ends a plug-in's process from any thread, also while another has its [`Host`].
#[derive(Clone)]
pub struct Ender {
    process: Arc<Process>,
    job: Arc<Job>,
}

impl Ender {
    /// Ends the process now, with everything it started. The host hears of it as of a plug-in that ended on its own.
    pub fn end(&self) {
        let _ = self.job.end();
    }

    /// What the process ended with, once it has ended.
    pub fn exit_code(&self) -> Option<u32> {
        self.process.exit_code()
    }

    /// The number of its own process, also once that ended.
    pub fn pid(&self) -> u32 {
        self.process.id()
    }

    /// The processes it runs in now, its own and those it started; none once it ended.
    pub fn members(&self) -> Vec<Member> {
        if self.process.exited() {
            return Vec::new();
        }
        let mut all = self.job.members();
        // Its own first.
        all.sort_by_key(|m| m.pid() != self.process.id());
        all
    }

    /// What all of them have for themselves, while it runs; none when one of them cannot be read.
    pub fn has(&self) -> Option<Has> {
        usage::total(&self.members(), Member::has)
    }

    /// What of that is in memory, as the Task Manager shows it.
    pub fn memory(&self) -> Option<u64> {
        self.has().map(|has| has.used)
    }

    /// The processor time of every process it has or had.
    pub fn cpu(&self) -> Option<Duration> {
        self.job.cpu()
    }

    /// Whether the process is gone, waiting for that up to `limit`.
    pub fn gone(&self, limit: Duration) -> bool {
        self.process.wait(Some(limit))
    }
}

/// One running plug-in. Dropping it ends the process at once, with everything it started.
pub struct Host {
    process: Arc<Process>,
    job: Arc<Job>,
    out: Writer,
    inbox: Arc<Inbox>,
    session: Session,
    limits: Limits,
    state: State,
    /// When the time is up for what the plug-in is handling, on the reader's clock.
    handling: Option<Instant>,
    /// How many frames had been read when the plug-in was handed something last: none of those takes it up.
    handed: u64,
}

impl Host {
    /// Starts the program. An error means that nothing runs.
    pub fn start(launch: &Launch, mut limits: Limits, wake: impl Fn() + Send + Sync + 'static) -> io::Result<Host> {
        for time in [&mut limits.time_to_start, &mut limits.time_per_message] {
            *time = (*time).min(LONGEST);
        }
        let data_dir = launch.data_dir.to_str().ok_or(io::ErrorKind::InvalidInput)?.to_string();
        let job = Arc::new(Job::leavable()?);
        // From here on a return ends the process with the job.
        let started = child::start(&launch.exe, command_line(&launch.exe), Some(&launch.data_dir), Some(&job), "plugin-writer")?;
        let process = Arc::new(started.process);
        let inbox = Arc::new(Inbox { state: Mutex::default(), changed: Condvar::new(), wake: Box::new(wake) });
        let threads = || std::thread::Builder::new();
        let to = inbox.clone();
        let reader = threads().name("plugin-reader".into()).spawn(move || read(started.incoming, &to))?;
        let (watched, its_job, to, writer) = (process.clone(), job.clone(), inbox.clone(), started.outgoing.clone());
        threads().name("plugin-watcher".into()).spawn(move || {
            watched.wait(None);
            // What it started ends with it, and lets go of the pipe if it holds it.
            let _ = its_job.end();
            to.exited();
            let_go(&reader);
            // Neither is what it reads of use, though a program it left behind may hold that pipe as well.
            writer.stop();
        })?;
        let mut session = Session::new(limits);
        session.may_stay = launch.stays.is_some();
        let host = Host { process, job, out: started.outgoing, inbox, session, limits, state: State::Starting(Instant::now() + limits.time_to_start), handling: None, handed: 0 };
        host.say(wire::encode(&ToProcess::Hello { api: API, data_dir, dark: launch.dark, language: launch.language.into(), gauges: true, strip: true, blocks: true, hosted: true, stacks: true, six: true, settings: launch.settings, moving: true, previews: true, rings: true, answers: true, pastes: true, switches: true, bar: true, host: std::process::id(), stays: launch.stays }, &[]));
        Ok(host)
    }

    /// The process's number, for `AllowSetForegroundWindow`.
    pub fn pid(&self) -> u32 {
        self.process.id()
    }

    pub fn ender(&self) -> Ender {
        Ender { process: self.process.clone(), job: self.job.clone() }
    }

    /// Whether the plug-in has yet to get done with something it was told: starting, or handling, as it is while more
    /// waits for it. One that was ended is at it until [`Step::Ended`] says so: what it was told never got done.
    pub fn at_work(&self) -> bool {
        matches!(self.state, State::Starting(_) | State::Ending(..)) || self.handling.is_some()
    }

    /// Whether the plug-in is at work or waits for an answer.
    pub fn busy(&self) -> bool {
        self.at_work() || self.session.has_work()
    }

    /// Whether the panel is open, to the program.
    pub fn is_open(&self) -> bool {
        self.session.is_open()
    }

    /// The last tree of the open panel.
    pub fn tree(&self) -> Option<&Tree> {
        self.session.tree()
    }

    /// A picture the plug-in sent, by its number.
    pub fn picture(&self, id: PictureId) -> Option<&[u8]> {
        self.session.picture(id)
    }

    /// The bytes of every picture kept, together.
    pub fn picture_bytes(&self) -> usize {
        self.session.picture_bytes()
    }

    /// A dropped file, by the number the plug-in knows it by.
    pub fn file(&self, id: FileId) -> Option<&Dropped> {
        self.session.file(id)
    }

    /// The panel opens, with what is kept for the plug-in; without a record the program keeps none.
    pub fn open(&mut self, record: Option<Record>) {
        self.open_from(None, record);
    }

    /// As [`Host::open`], from the plug-in's answer to the [`Host::ask`] of this number. The text it was about follows with
    /// [`Host::input`].
    pub fn open_from(&mut self, answer: Option<u32>, record: Option<Record>) {
        self.tell(|s| s.open(answer, record));
    }

    /// Asks the plug-in, whose manifest has `answers`, what it has to say to `text`, with a panel open or not. The number is a higher
    /// one each time, and [`Action::Answer`] names it. What was asked before is asked no more: its answer is passed over, and it is
    /// not told of it if it waits still. None when nothing is asked: `text` is empty but for white space or longer than
    /// [`process::MAX_ASK`], or the plug-in ends. Whether the text is one for this plug-in the program has seen before
    /// ([`ft_plugin_core::manifest::Answers`]). One made with an SDK from before this never answers: it is [`Step::Done`] with the
    /// question all the same.
    pub fn ask(&mut self, text: &str, from: AskFrom) -> Option<u32> {
        let mut asked = None;
        self.tell(|s| asked = s.ask(text, from));
        asked
    }

    /// How the service stands that the plug-in is an app of: before the first [`Host::open`], and whenever it changes. Never
    /// for a plug-in that is no app: it is told of none, and its tools are refused.
    pub fn app(&mut self, app: AppState) {
        self.tell(|s| s.app(app));
    }

    /// How the person's account stands for the plug-in, as [`Host::app`]: never for one that does not use it.
    pub fn account(&mut self, account: AccountState) {
        self.tell(|s| s.account(account));
    }

    /// The panel closes, and the process goes on; [`Host::quit`] ends it.
    pub fn close(&mut self) {
        self.tell(Session::close);
    }

    /// The person looks at the plug-in's settings, with its panel open or not, with what is kept for it. `session` is another
    /// each time; [`Action::Settings`] names it.
    pub fn open_settings(&mut self, session: u32, record: Option<Record>) {
        self.tell(|s| s.open_settings(session, record));
    }

    /// The person set row `id` of them. The page as it is, when that is not to be had any more: the plug-in is not told then.
    pub fn set(&mut self, id: &str, value: Value) -> Option<Action> {
        let mut back = None;
        self.tell(|s| back = s.set(id, value));
        back
    }

    /// They look at them no more.
    pub fn close_settings(&mut self) {
        self.tell(Session::close_settings);
    }

    /// Whether they are open, to the program.
    pub fn has_settings_open(&self) -> bool {
        self.session.has_settings_open()
    }

    pub fn theme(&mut self, dark: bool) {
        self.tell(|s| s.theme(dark));
    }

    /// The interface is in another language from now on, given as [`Launch::language`] is.
    pub fn language(&mut self, language: &'static str) {
        self.tell(|s| s.language(language));
    }

    /// The input window came up.
    pub fn shown(&mut self) {
        self.tell(Session::shown);
    }

    /// The person did this on the plug-in's strip.
    pub fn strip(&mut self, act: Act) {
        self.tell(|s| s.strip(act));
    }

    /// Show the file, or the folder, at `path`, in UTF-16 as Windows has it, beside the results. `number` is another one each time;
    /// [`Action::Preview`] names it. What was wanted before is not any more.
    pub fn preview(&mut self, number: u32, folder: bool, path: Vec<u16>) {
        self.tell(|s| s.preview(Some((number, folder, path))));
    }

    /// Nothing is to be seen there any more.
    pub fn preview_over(&mut self) {
        self.tell(|s| s.preview(None));
    }

    /// Whether process `pid` is one the plug-in runs in: its own, or one it started.
    pub fn has_process(&self, pid: u32) -> bool {
        pid != 0 && (pid == self.process.id() || self.job.has(pid))
    }

    /// Whether it is kept running from now on, for a plug-in that was told so at its start ([`Launch::stays`]).
    pub fn stays(&mut self, on: bool) {
        self.tell(|s| s.stays(on));
    }

    /// The person is about to remove the plug-in. [`Action::Removal`] is its answer, which takes as long as the person does.
    pub fn removing(&mut self) {
        self.tell(Session::removing);
    }

    /// What was typed after the keyword, whole.
    pub fn input(&mut self, text: &str) {
        self.tell(|s| s.input(text));
    }

    /// A component was used. Files dropped go through [`Host::drop_files`].
    pub fn event(&mut self, event: Event) {
        self.tell(|s| s.event(event));
    }

    /// Files dropped on the drop zone `zone`; the ones it takes are told to the plug-in.
    pub fn drop_files(&mut self, zone: &str, files: Vec<Dropped>) {
        self.tell(|s| s.drop_files(zone, files));
    }

    /// The answer to an [`Action::Read`]: `bytes` with `Data`. One to a request that is not open any more is passed over,
    /// here and in the five below.
    pub fn file_read(&mut self, request: RequestId, outcome: FileOutcome, bytes: Vec<u8>) {
        self.tell(|s| s.file_read(request, outcome, bytes));
    }

    /// The answer to an [`Action::Write`]: the file as written, or why not.
    pub fn written(&mut self, request: RequestId, outcome: Result<PathBuf, WriteOutcome>) {
        self.tell(|s| s.written(request, outcome));
    }

    /// The answer to an [`Action::Http`]: `body` with `Response`.
    pub fn http(&mut self, request: RequestId, outcome: HttpOutcome, body: Vec<u8>) {
        self.tell(|s| s.http(request, outcome, body));
    }

    /// The answer to an [`Action::Save`].
    pub fn saved(&mut self, request: RequestId, outcome: SaveOutcome) {
        self.tell(|s| s.saved(request, outcome));
    }

    /// The answer to an [`Action::Tool`]: `result` with `Done`.
    pub fn tool_done(&mut self, request: RequestId, outcome: ToolOutcome, result: Vec<u8>) {
        self.tell(|s| s.tool_done(request, outcome, result));
    }

    /// The answer to an [`Action::Pass`]: the pass with `Granted`.
    pub fn passed(&mut self, request: RequestId, outcome: PassOutcome, pass: Vec<u8>) {
        self.tell(|s| s.passed(request, outcome, pass));
    }

    /// Tells the plug-in to end, and ends it when it has not after [`QUIT_GRACE`]. Nothing it sends from now on counts;
    /// what is left is [`Step::Ended`]. With its panel open it is told `Close` first, unless it is at work: then it hears of
    /// the end alone, which does not wait for it to get done.
    pub fn quit(&mut self) {
        if !matches!(self.state, State::Starting(_) | State::Running) {
            return;
        }
        // The panel's first: one that is not at work takes up one of the two before the end.
        self.session.close();
        self.session.close_settings();
        self.hand_over();
        self.session.drop_waiting();
        // The writer's queue holds the few frames that may be on their way.
        self.say(wire::encode(&ToProcess::Quit, &[]));
        self.inbox.hush();
        (self.state, self.handling) = (State::Quitting(Instant::now() + QUIT_GRACE), None);
    }

    /// Ends the process now and waits for it to be gone, up to `limit`: whether it is.
    pub fn end(self, limit: Duration) -> bool {
        let _ = self.job.end();
        self.process.wait(Some(limit))
    }

    /// When [`Host::next`] is to be called though nothing came.
    pub fn due(&self) -> Option<Instant> {
        match self.state {
            State::Starting(at) => Some(at + self.inbox.paused()),
            State::Running => self.handling.map(|at| at + self.inbox.paused()),
            State::Quitting(at) => Some(at),
            State::Ending(_, at) => at,
            State::Over => None,
        }
    }

    /// The next thing the plug-in did, or none until `wake` or [`Host::due`].
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<Step> {
        // Frames that come to nothing are passed over here, but not without end: a plug-in may send them faster than that.
        for _ in 0..=MAX_WAITING {
            match &self.state {
                State::Over => return None,
                State::Ending(end, at) => {
                    let end = end.clone();
                    if self.process.exited() {
                        self.state = State::Over;
                        return Some(Step::Ended(end));
                    }
                    if at.is_none_or(|at| Instant::now() < at) {
                        return None;
                    }
                    self.state = State::Ending(end.clone(), None);
                    return Some(Step::NotGone(end));
                }
                State::Starting(_) | State::Running | State::Quitting(_) => {}
            }
            if self.session.take_untold() {
                return Some(Step::Action(Action::Notify { text: TOO_LONG.into(), level: protocol::Level::Warning }));
            }
            match self.inbox.take() {
                Taken::Frame(frame) => match self.receive(frame) {
                    Ok(Some(step)) => return Some(step),
                    Ok(None) => {}
                    Err(fault) => self.finish(End::Fault(fault)),
                },
                // It closed the pipe first and still has its time: the watcher tells when it is gone.
                Taken::Over { .. } if matches!(self.state, State::Quitting(until) if Instant::now() < until) && !self.process.exited() => return None,
                Taken::Over { broken } => self.finish(match self.state {
                    State::Quitting(_) => End::Quit,
                    _ if broken => End::Fault(Fault::Stream),
                    _ => End::Exited,
                }),
                Taken::Nothing(at_the_time) => {
                    if self.due().is_none_or(|at| at_the_time < at) {
                        return None;
                    }
                    self.finish(match self.state {
                        State::Quitting(_) => End::Quit,
                        State::Starting(_) => End::Fault(Fault::Start),
                        _ => End::Fault(Fault::Time),
                    });
                }
            }
        }
        (self.inbox.wake)();
        None
    }

    /// One frame. It counts as of when it was read, so that a program late to look does not count against the plug-in.
    fn receive(&mut self, Frame { bytes: frame, came, number }: Frame) -> Result<Option<Step>, Fault> {
        // A plug-in that never gets done while it goes on sending is one that hangs all the same.
        match self.state {
            State::Starting(until) if came >= until => return Err(Fault::Start),
            _ if self.handling.is_some_and(|until| came >= until) => return Err(Fault::Time),
            _ => {}
        }
        if frame.len() > self.limits.frame_bytes {
            return Err(Fault::Wire(wire::Error::Oversize));
        }
        match wire::from_plugin(&frame) {
            Ok((message, payload)) => {
                if let State::Starting(_) = self.state {
                    return Err(Fault::Order);
                }
                let action = self.session.receive(message, payload)?;
                // It may have closed the panel, or left an answer to hand over.
                self.hand_over();
                Ok(action.map(Step::Action))
            }
            Err(wire::Error::Json) => match (wire::decode(&frame).map_err(Fault::Wire)?.0, &self.state) {
                (FromProcess::Ready { api: API }, State::Starting(_)) => {
                    self.state = State::Running;
                    self.hand_over();
                    Ok(None)
                }
                (FromProcess::Ready { api }, State::Starting(_)) => Err(Fault::Api(api)),
                (FromProcess::Taken, State::Running) if number >= self.handed && self.handling.is_some() && self.session.take_up() => Ok(None),
                (FromProcess::Done, State::Running) if self.session.is_taken_up() && self.handling.take().is_some() => {
                    self.session.done();
                    self.hand_over();
                    Ok(Some(Step::Done))
                }
                _ => Err(Fault::Order),
            },
            Err(other) => Err(Fault::Wire(other)),
        }
    }

    fn tell(&mut self, what: impl FnOnce(&mut Session)) {
        if let State::Starting(_) | State::Running = self.state {
            what(&mut self.session);
            self.hand_over();
        }
    }

    /// The next thing that waits, once the plug-in is done with the last.
    fn hand_over(&mut self) {
        if self.handling.is_some() || !matches!(self.state, State::Running) {
            return;
        }
        let (frame, payload) = loop {
            let (message, payload) = match self.session.hand_over() {
                Some(Outgoing::Message(message, payload)) => (message, payload),
                Some(Outgoing::Own(message)) => (message, Vec::new()),
                Some(Outgoing::Theme(dark)) => break (wire::encode(&ToProcess::Theme { dark }, &[]), Vec::new()),
                Some(Outgoing::Language(language)) => break (wire::encode(&ToProcess::Language { language: language.into() }, &[]), Vec::new()),
                Some(Outgoing::Shown) => break (wire::encode(&ToProcess::Shown, &[]), Vec::new()),
                Some(Outgoing::Strip(act)) => break (wire::encode(&ToProcess::Strip(act), &[]), Vec::new()),
                Some(Outgoing::Preview(Some((number, folder, path)))) => break (wire::encode(&ToProcess::Preview { number, folder }, &[]), ft_plugin_core::preview::payload(&path)),
                Some(Outgoing::Preview(None)) => break (wire::encode(&ToProcess::PreviewOver, &[]), Vec::new()),
                Some(Outgoing::Stays(on)) => break (wire::encode(&ToProcess::Stays { on }, &[]), Vec::new()),
                Some(Outgoing::Ask { ask, text, from }) => break (wire::encode(&ToProcess::Ask { ask, text, from }, &[]), Vec::new()),
                Some(Outgoing::Removing) => break (wire::encode(&ToProcess::Removing, &[]), Vec::new()),
                None => return,
            };
            let frame = wire::to_plugin(&message, &[]);
            if wire::fits(&frame) && payload.len() <= wire::MAX_PAYLOAD {
                break (frame, payload);
            }
            self.session.too_long(message);
        };
        let parts = frame_parts(frame, payload);
        // Not before the frame is made: that may take a while, and is not the plug-in's time.
        let (now, read) = {
            let state = self.inbox.state();
            (state.now(), state.read)
        };
        self.handed = read;
        self.handling = Some(now + self.limits.time_per_message);
        if let Some([first, second]) = parts {
            self.enqueue(first, second);
        }
    }

    fn say(&self, frame: Vec<u8>) {
        if let Ok(length) = process::prefix(&frame) {
            self.enqueue(length.to_vec(), frame);
        }
    }

    /// One that does not go out is not waited for longer than any other: a process that is gone is the reader's
    /// to tell, and one that reads nothing any more runs out of time.
    fn enqueue(&self, first: Vec<u8>, second: Vec<u8>) {
        let _ = self.out.enqueue(first).and_then(|()| self.out.enqueue(second));
    }

    fn finish(&mut self, end: End) {
        let _ = self.job.end();
        self.inbox.forget();
        self.session.drop_waiting();
        (self.state, self.handling) = (State::Ending(end, Some(Instant::now() + LAST_WAIT)), None);
    }
}

/// Keep two writer slots per frame. With a payload the JSON goes with the stream prefix
/// so the writer can take the payload itself, without keeping a file read's spare capacity.
fn frame_parts(frame: Vec<u8>, mut payload: Vec<u8>) -> Option<[Vec<u8>; 2]> {
    let length = process::prefix_for_len(frame.len().checked_add(payload.len())?).ok()?;
    if payload.is_empty() {
        return Some([length.to_vec(), frame]);
    }
    let mut head = Vec::with_capacity(length.len() + frame.len());
    head.extend_from_slice(&length);
    head.extend_from_slice(&frame);
    payload.shrink_to_fit();
    Some([head, payload])
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.job.end();
        self.inbox.forget();
    }
}

/// The program's path in quotes, which no path holds, and nothing after it.
fn command_line(exe: &Path) -> Vec<u16> {
    let quote = OsStr::new("\"");
    [quote, exe.as_os_str(), quote].into_iter().flat_map(OsStr::encode_wide).chain([0]).collect()
}

/// What was read and not taken yet.
struct Inbox {
    state: Mutex<Waiting>,
    changed: Condvar,
    wake: Box<dyn Fn() + Send + Sync>,
}

struct Frame {
    bytes: Vec<u8>,
    /// When it was read, on the reader's clock.
    came: Instant,
    /// Frames read before it.
    number: u64,
}

#[derive(Default)]
struct Waiting {
    frames: VecDeque<Frame>,
    bytes: usize,
    /// Frames read, all together.
    read: u64,
    /// Since when the reader has one more frame than there is room for.
    since: Option<Instant>,
    /// How long it waited for room before that, all together.
    paused: Duration,
    /// Nothing more will be read.
    over: bool,
    /// Because what came is not frames.
    broken: bool,
    /// What comes is thrown away, and the reader goes on for the end.
    hushed: bool,
    /// Nobody will take what comes, nor the end.
    forgotten: bool,
}

impl Waiting {
    /// The reader's clock, which stands still while it waits for room.
    fn now(&self) -> Instant {
        self.since.unwrap_or_else(Instant::now) - self.paused
    }

    fn full(&self, more: usize) -> bool {
        !self.frames.is_empty() && (self.frames.len() >= MAX_WAITING || self.bytes + more > MAX_FRAME)
    }

    fn clear(&mut self) {
        self.frames = VecDeque::new();
        self.bytes = 0;
    }
}

enum Taken {
    Frame(Frame),
    /// There was none at this time.
    Nothing(Instant),
    Over { broken: bool },
}

impl Inbox {
    fn state(&self) -> MutexGuard<'_, Waiting> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for room; false when nobody is there to take any more.
    fn put(&self, frame: Vec<u8>) -> bool {
        let mut state = self.state();
        // Both as of now: what is handed over while this waits for room is not what it answers.
        let (came, number) = (state.now(), state.read);
        state.read += 1;
        while !state.forgotten && !state.hushed && state.full(frame.len()) {
            state.since.get_or_insert_with(Instant::now);
            state = self.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        if let Some(since) = state.since.take() {
            state.paused += since.elapsed();
            self.changed.notify_all();
        }
        if state.forgotten || state.over {
            return false;
        }
        if state.hushed {
            return true;
        }
        state.bytes += frame.len();
        state.frames.push_back(Frame { bytes: frame, came, number });
        drop(state);
        (self.wake)();
        true
    }

    fn over(&self, broken: bool) {
        let mut state = self.state();
        // One that was not waited for any longer says nothing more.
        if !state.over {
            (state.over, state.broken) = (true, broken);
        }
        drop(state);
        self.changed.notify_all();
        (self.wake)();
    }

    /// The process is gone. The reader has what it wrote last in a moment, once there is room for it; it gets no longer
    /// than that, for the pipe may be held by a program that was started outside the job.
    fn exited(&self) {
        (self.wake)();
        let mut state = self.state();
        let until = state.now() + LAST_READ;
        while !state.over && !state.forgotten {
            let left = until.saturating_duration_since(state.now());
            state = if left.is_zero() {
                state.over = true;
                state
            } else if state.since.is_some() {
                self.changed.wait(state).unwrap_or_else(PoisonError::into_inner)
            } else {
                self.changed.wait_timeout(state, left).unwrap_or_else(PoisonError::into_inner).0
            };
        }
        drop(state);
        (self.wake)();
    }

    /// How long the reader has waited for room, all together.
    fn paused(&self) -> Duration {
        let state = self.state();
        state.paused + state.since.map_or(Duration::ZERO, |s| s.elapsed())
    }

    /// Nothing but the end is of interest from now on.
    fn hush(&self) {
        let mut state = self.state();
        state.hushed = true;
        state.clear();
        drop(state);
        self.changed.notify_all();
    }

    fn take(&self) -> Taken {
        let mut state = self.state();
        if let Some(frame) = state.frames.pop_front() {
            state.bytes -= frame.bytes.len();
            drop(state);
            self.changed.notify_all();
            return Taken::Frame(frame);
        }
        if state.over {
            Taken::Over { broken: state.broken }
        } else {
            // Told while nothing can come in between: a frame that is there in time is not missed for its deadline.
            Taken::Nothing(Instant::now())
        }
    }

    fn forget(&self) {
        let mut state = self.state();
        state.forgotten = true;
        state.clear();
        drop(state);
        self.changed.notify_all();
    }
}

/// The reader ends, once nothing it reads is of use: it may wait in a pipe that a program started outside the job holds.
fn let_go(reader: &JoinHandle<()>) {
    while !reader.is_finished() {
        std::thread::sleep(Duration::from_millis(10));
        child::interrupt(reader);
    }
}

fn read(mut from: File, to: &Inbox) {
    loop {
        match process::read_frame(&mut from) {
            Ok(Some(frame)) => {
                if !to.put(frame) {
                    return;
                }
            }
            Ok(None) => return to.over(false),
            // A process that is ended while it writes leaves half a frame.
            Err(e) => return to.over(e.kind() == io::ErrorKind::InvalidData),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inbox() -> Arc<Inbox> {
        Arc::new(Inbox { state: Mutex::default(), changed: Condvar::new(), wake: Box::new(|| {}) })
    }

    #[test]
    fn both_writer_slots_together_are_the_original_stream() {
        let mut expected = Vec::new();
        let mut stream = Vec::new();
        for size in [0, 1, 4096] {
            let message = protocol::ToPlugin::File { request: RequestId(7), outcome: FileOutcome::Data { size } };
            let payload = vec![0xff; size as usize];
            process::write_frame(&mut expected, &wire::to_plugin(&message, &payload)).unwrap();
            let original = payload.as_ptr();
            let [first, second] = frame_parts(wire::to_plugin(&message, &[]), payload).unwrap();
            if size == 0 {
                assert_eq!(first.len(), wire::HEADER);
            } else {
                assert_eq!(second.as_ptr(), original);
            }
            stream.extend(first);
            stream.extend(second);
        }
        assert_eq!(stream, expected);
    }

    #[test]
    fn the_writer_does_not_hold_spare_payload_capacity() {
        let mut bytes = Vec::with_capacity(1 << 20);
        bytes.extend_from_slice(b"abc");
        let message = protocol::ToPlugin::File { request: RequestId(1), outcome: FileOutcome::Data { size: 3 } };
        let [_, payload] = frame_parts(wire::to_plugin(&message, &[]), bytes).unwrap();
        assert_eq!(payload, b"abc");
        assert_eq!(payload.capacity(), payload.len());
    }

    #[test]
    fn the_reader_waits_for_room_and_the_end_comes_after_every_frame() {
        let to = inbox();
        let reader = {
            let to = to.clone();
            std::thread::spawn(move || {
                for i in 0..3 * MAX_WAITING {
                    assert!(to.put(vec![0; i]));
                }
                to.over(true);
            })
        };
        let mut seen = 0;
        loop {
            assert!(to.state().frames.len() <= MAX_WAITING);
            match to.take() {
                Taken::Frame(frame) => {
                    assert_eq!((frame.bytes.len(), frame.number), (seen, seen as u64));
                    seen += 1;
                }
                Taken::Nothing(_) => std::thread::sleep(Duration::from_millis(1)),
                Taken::Over { broken } => break assert!(broken),
            }
        }
        reader.join().unwrap();
        assert_eq!(seen, 3 * MAX_WAITING);
    }

    #[test]
    fn a_wait_for_room_is_not_the_plug_ins_time_and_does_not_end_the_reading() {
        let to = inbox();
        for _ in 0..MAX_WAITING {
            assert!(to.put(vec![1]));
        }
        let (reader, watcher) = (to.clone(), to.clone());
        let reader = std::thread::spawn(move || {
            assert!(reader.put(vec![2]) && reader.put(vec![3]));
            reader.over(false);
        });
        while to.state().since.is_none() {
            std::thread::sleep(Duration::from_millis(1));
        }
        let (stood, began) = (to.state().now(), Instant::now());
        let watcher = std::thread::spawn(move || watcher.exited());
        // The process is long gone when the program takes the first frame.
        std::thread::sleep(LAST_READ + Duration::from_millis(200));
        assert_eq!(to.state().now(), stood);
        assert!(!to.state().over && to.paused() >= LAST_READ);
        let mut last = Vec::new();
        loop {
            match to.take() {
                Taken::Frame(Frame { bytes, came, .. }) => {
                    assert!(came < began + LAST_READ, "stamped as if the reader had not waited");
                    last = bytes;
                }
                Taken::Nothing(_) => std::thread::sleep(Duration::from_millis(1)),
                Taken::Over { broken } => break assert!(!broken),
            }
        }
        assert_eq!(last, [3], "nothing it wrote is lost");
        reader.join().unwrap();
        watcher.join().unwrap();
    }

    #[test]
    fn a_pipe_somebody_else_holds_is_not_read_for_ever() {
        let to = inbox();
        to.exited();
        assert!(matches!(to.take(), Taken::Over { broken: false }));
        assert!(!to.put(vec![1]), "the reader ends");
        to.over(true);
        assert!(matches!(to.take(), Taken::Over { broken: false }), "how it ends is of no interest");
        // Waiting in the read itself, with the other end open.
        let (from, held) = child::pipe().unwrap();
        let reader = std::thread::spawn(move || read(from, &to));
        let_go(&reader);
        reader.join().unwrap();
        drop(held);
    }

    #[test]
    fn a_hushed_reader_goes_on_and_keeps_nothing() {
        let to = inbox();
        for _ in 0..MAX_WAITING {
            assert!(to.put(vec![1]));
        }
        to.hush();
        for _ in 0..2 * MAX_WAITING {
            assert!(to.put(vec![1]));
        }
        assert!(matches!(to.take(), Taken::Nothing(_)) && to.state().bytes == 0);
        to.over(false);
        assert!(matches!(to.take(), Taken::Over { .. }));
    }

    #[test]
    fn a_reader_waiting_for_room_is_let_go_when_the_host_is_dropped() {
        let to = inbox();
        for _ in 0..MAX_WAITING {
            assert!(to.put(vec![1]));
        }
        let reader = {
            let to = to.clone();
            std::thread::spawn(move || to.put(vec![1]))
        };
        std::thread::sleep(Duration::from_millis(10));
        to.forget();
        assert!(!reader.join().unwrap());
    }

    /// A host whose process is one that says nothing and goes on; what a plug-in would say is put in its inbox.
    fn silent() -> Host {
        let host = Host::start(&Launch { exe: host_program(), data_dir: std::env::temp_dir(), dark: false, language: "en", settings: true, stays: None }, Limits::default(), || {}).unwrap();
        says(&host, &FromProcess::Ready { api: API });
        host
    }

    fn host_program() -> PathBuf {
        PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(r"System32\sort.exe")
    }

    fn says(host: &Host, message: &FromProcess) {
        assert!(host.inbox.put(wire::encode(message, &[])));
    }

    /// Opened, and done with it.
    fn opened() -> Host {
        let mut host = silent();
        host.open(None);
        assert_eq!(host.next(), None);
        does(&mut host);
        host
    }

    /// It takes up what it was handed, and is done with it.
    fn does(host: &mut Host) {
        says(host, &FromProcess::Taken);
        says(host, &FromProcess::Done);
        assert_eq!(host.next(), Some(Step::Done));
    }

    #[test]
    fn what_a_thread_sent_without_a_panel_is_not_the_next_ones_however_late_it_is_read() {
        let mut host = opened();
        host.close();
        does(&mut host);
        host.open(None);
        // Read after `Open` was handed over, and sent before the plug-in had it.
        says_to(&host, &protocol::FromPlugin::Close);
        assert_eq!(host.next(), None);
        assert!(host.is_open());
        says(&host, &FromProcess::Taken);
        says_to(&host, &protocol::FromPlugin::Close);
        assert_eq!(host.next(), Some(Step::Action(Action::Close)));
        assert!(!host.is_open());
    }

    #[test]
    fn a_message_is_taken_up_once_and_before_it_is_done_with() {
        for said in [&[FromProcess::Done][..], &[FromProcess::Taken, FromProcess::Taken]] {
            let mut host = opened();
            host.input("a");
            said.iter().for_each(|m| says(&host, m));
            assert_eq!(ended(&mut host), End::Fault(Fault::Order), "{said:?}");
        }
        let mut host = opened();
        says(&host, &FromProcess::Taken);
        assert_eq!(ended(&mut host), End::Fault(Fault::Order), "nothing was handed over");
    }

    #[test]
    fn a_done_from_before_a_message_is_not_the_answer_to_it() {
        let mut host = opened();
        host.input("a");
        host.input("b");
        says(&host, &FromProcess::Taken);
        says(&host, &FromProcess::Done);
        says(&host, &FromProcess::Taken);
        says(&host, &FromProcess::Done);
        assert_eq!(host.next(), Some(Step::Done), "with \"a\"; \"b\" is handed over");
        assert_eq!(ended(&mut host), End::Fault(Fault::Order));
    }

    /// How it ended, once it is gone: at the first look, or a moment later.
    fn ended(host: &mut Host) -> End {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            match host.next() {
                Some(Step::Ended(end)) => return end,
                None if Instant::now() < until => std::thread::sleep(Duration::from_millis(1)),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn a_process_that_does_not_go_is_said_to_be_there_until_it_is_gone() {
        let mut host = opened();
        host.state = State::Ending(End::Quit, Some(Instant::now()));
        assert_eq!(host.next(), Some(Step::NotGone(End::Quit)));
        assert_eq!((host.next(), host.due()), (None, None), "said once");
        assert!(host.at_work() && !host.ender().gone(Duration::ZERO));
        host.ender().end();
        assert_eq!(ended(&mut host), End::Quit);
        assert!(host.ender().gone(Duration::ZERO) && host.next().is_none());
    }

    #[test]
    fn a_plug_in_that_closes_its_pipe_first_still_has_its_time_to_end() {
        let mut host = opened();
        host.quit();
        host.inbox.over(false);
        assert_eq!(host.next(), None);
        assert!(matches!(host.state, State::Quitting(_)) && !host.process.exited());
        host.ender().end();
        assert_eq!(ended(&mut host), End::Quit);

        let mut host = opened();
        host.quit();
        host.inbox.over(false);
        host.state = State::Quitting(Instant::now());
        assert_eq!(ended(&mut host), End::Quit, "and no more than that");
    }

    #[test]
    fn a_number_used_twice_at_once_is_a_fault_though_the_first_was_answered() {
        let mut host = opened();
        for _ in 0..2 {
            says_to(&host, &protocol::FromPlugin::Save { request: RequestId(1) });
        }
        // Without a record the first is answered by the host itself, and at once.
        assert_eq!(ended(&mut host), End::Fault(Fault::Request(RequestId(1))));
    }

    /// One whose SDK is from before the questions says nothing to them, and is done with them.
    #[test]
    fn a_question_is_handed_over_as_any_message_and_may_come_to_nothing() {
        let mut host = silent();
        assert_eq!(host.ask("love", AskFrom::Typed), Some(1), "before it is ready");
        assert_eq!(host.next(), None);
        assert!(host.at_work());
        does(&mut host);
        assert!(!host.busy());
        assert_eq!(host.ask("love", AskFrom::Keyword), Some(2));
        says(&host, &FromProcess::Taken);
        says_to(&host, &protocol::FromPlugin::Answer { ask: 2, answer: None });
        assert_eq!(host.next(), Some(Step::Action(Action::Answer { ask: 2, answer: None })));
        host.quit();
        assert_eq!(host.ask("love", AskFrom::Typed), None);
    }

    fn says_to(host: &Host, message: &protocol::FromPlugin) {
        assert!(host.inbox.put(wire::encode(message, &[])));
    }

    #[test]
    fn what_is_longer_than_a_frame_is_passed_over_and_not_waited_for() {
        let mut host = opened();
        host.input(&"x".repeat(wire::MAX_JSON + 1));
        assert!(host.handling.is_none());
        assert_eq!(host.next(), Some(Step::Action(Action::Notify { text: TOO_LONG.into(), level: protocol::Level::Warning })));
        host.event(Event::Clicked { id: "apply".into() });
        assert!(host.handling.is_none() && host.next().is_none(), "nothing is done with the text before");
        host.input("y");
        assert!(host.handling.is_some());
    }

    #[test]
    fn a_frame_that_waits_for_room_was_read_before_what_is_handed_over_meanwhile() {
        let mut host = silent();
        assert_eq!(host.next(), None, "ready");
        for _ in 0..MAX_WAITING {
            says(&host, &FromProcess::Done);
        }
        let to = host.inbox.clone();
        let reader = std::thread::spawn(move || to.put(wire::encode(&FromProcess::Taken, &[])));
        while host.inbox.state().since.is_none() {
            std::thread::sleep(Duration::from_millis(1));
        }
        host.open(None);
        host.inbox.state().clear();
        host.inbox.changed.notify_all();
        assert!(reader.join().unwrap());
        let Taken::Frame(frame) = host.inbox.take() else { panic!("the one that waited") };
        assert!(frame.number < host.handed);
        assert_eq!(host.receive(frame), Err(Fault::Order), "it does not take up what came after it");
    }

    #[test]
    fn a_plug_in_at_work_is_told_to_quit_and_nothing_else() {
        let mut host = opened();
        host.input("a");
        let handed = host.handed;
        says(&host, &FromProcess::Done);
        host.quit();
        assert_eq!(host.handed, handed, "`Close` is not handed over");
        assert!(!host.busy(), "nor waited with");
        let mut host = opened();
        let handed = host.handed;
        host.quit();
        assert!(host.handed > handed, "it was idle");
        assert!(!host.busy());
        // Not even ready, with `Open` waiting.
        let exe = host_program();
        let mut host = Host::start(&Launch { exe, data_dir: std::env::temp_dir(), dark: false, language: "en", settings: true, stays: None }, Limits::default(), || {}).unwrap();
        host.open(None);
        assert!(host.busy());
        host.quit();
        assert!(!host.busy());
    }

    #[test]
    fn the_command_line_is_the_quoted_program() {
        let line = command_line(Path::new(r"C:\插件 x\a.exe"));
        assert_eq!(String::from_utf16(&line).unwrap(), "\"C:\\插件 x\\a.exe\"\0");
    }
}
