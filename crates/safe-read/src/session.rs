//! What becomes of a preview: a machine without a clock, a thread or a file of its own. It is told what happened and when,
//! and says what to do about it. Only the last file chosen counts; what is still heard of one before is not listened to.

use std::ffi::OsString;
use std::os::windows::io::OwnedHandle;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::book::{Answer, Ask as Wish, Book, Failed, Tell as Want};
use crate::facts::{About, Count, Counting, Drive, Fact, Halt, Picture, Tree};
use crate::film::{Ask, Film, Frame};
use crate::kind::Format;
use crate::location::{extension, visible};
use crate::play::{Command, Going, Play, Tell};
use crate::problems::Problem;
use crate::reason::{Limit, Reason};
use crate::view::{Card, Content, Partial, State, Unit, View, Why};
use crate::worker::{path_from_bytes, End, Mark, Order, Said};

/// How long nothing at all may come from the disk or the network.
const SILENCE: Duration = Duration::from_secs(8);
/// How long the decoder may be at work before something shows, and again before more does. What it waits for the disk does
/// not count.
const WORK: Duration = Duration::from_secs(10);
/// The same for one thing that is asked for of a file that is read as it is looked at.
const MAKE: Duration = Duration::from_secs(8);
/// And if nobody wants it any more: what else there is to do does not wait for that, nor does the computer work for nobody.
const UNWANTED: Duration = Duration::from_secs(1);
/// How long a folder may be counted in all. That is no work of a decoder's, nor does it end with its first ten seconds.
const COUNT: Duration = Duration::from_secs(60);
/// Another computer's file nothing was heard of for this long is out of reach. It is looked at more often than that.
const UNHEARD: Duration = Duration::from_secs(9);
/// What a worker that plays may take, if that is more than others may: what decodes a film is in there with it.
const PLAYS: u64 = 280 << 20;

/// What the person chose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selected {
    File(PathBuf),
    /// The same of what is known to be a folder or a drive: what is after a dot in its name is no extension.
    Folder(PathBuf),
    /// One of Windows' own.
    Place {
        place: Place,
        name: String,
    },
    /// Something that is no file of a disk, with what File Explorer knows of it. Nothing of it is read.
    Item {
        name: String,
        size: Option<u64>,
        modified: Option<u64>,
    },
    /// A file of a kind the person does not want to see, by its name. Nothing of it is read.
    Skipped(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// All drives.
    Computer,
    /// The recycle bin.
    Bin,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Effect {
    Show(View),
    /// End the worker there is, if any.
    Stop,
    Start {
        run: u64,
        /// None unless there is something to look at.
        path: OsString,
        order: Order,
    },
    Watch {
        run: u64,
        path: OsString,
        mark: Mark,
    },
    Unwatch,
    /// Have the worker make so many more pictures.
    Next(u32),
    /// Have it do this with what plays.
    Play(Command),
    /// Have it make what is wanted now. A new one is asked first what it has to know.
    Want(bool),
    Log(Problem),
}

/// What a look at the file found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    Same,
    Changed,
    Gone,
}

pub(crate) struct Session {
    /// The most memory the worker and what it made may take together.
    budget: u64,
    chosen: Option<Selected>,
    /// The number of that choice.
    choice: u64,
    run: u64,
    phase: Phase,
    view: View,
    found: Option<(OsString, Mark)>,
    /// By its content.
    format: Option<Format>,
    /// Bytes in the parts that came.
    held: u64,
    /// How much is shown, of how much.
    shown: u64,
    total: Option<u64>,
    unit: Unit,
    /// For the card, if there is to be one.
    kind: Fact<String>,
    icon: Option<Picture>,
    /// How more pictures are asked for, of a file that moves.
    ask: Ask,
    /// The content is there and moves, so its worker is as well.
    moves: Option<Moves>,
    /// How what plays is told what to do.
    tell: Tell,
    /// The same for what plays.
    plays: Option<Plays>,
    /// The surface of what is about to play, as it is known in this process.
    pub picture: Option<OwnedHandle>,
    want: Want,
    /// It is read as it is looked at, for which there is a worker too.
    reads: Option<Reads>,
}

struct Plays {
    play: Play,
    work: Work,
}

/// The pictures after the first one.
struct Moves {
    film: Film,
    /// What came of the next one.
    parts: Vec<Arc<[u8]>>,
    bytes: u64,
    work: Work,
}

/// What is read as it is looked at.
struct Reads {
    book: Book,
    /// What came of the next answer.
    parts: Vec<Arc<[u8]>>,
    bytes: u64,
    work: Work,
    /// The number of what is being made, and what it is if somebody wanted it still.
    at: Option<(u64, Option<Wish>)>,
    /// Another worker took the place of the one before and is not as far yet.
    is_new: bool,
    /// Whether this worker has made anything that was asked for.
    has_answered: bool,
    /// How often it told something that nobody asked for, and the most any one before it did.
    told: (u32, u32),
}

impl Reads {
    /// How long the worker may be at what it does.
    fn limit(&self) -> Duration {
        let is_wanted = |n: u64| n == 0 || self.book.asked(n).is_some();
        match &self.at {
            _ if self.is_new => WORK,
            Some((n, _)) if !is_wanted(*n) => UNWANTED,
            _ => MAKE,
        }
    }

    fn due(&self) -> Option<Instant> {
        self.work.due(self.limit())
    }

    /// Whether this worker was of any use. If not, one more would not be; and one that only got as far as another did is of
    /// none.
    fn is_of_use(&self) -> bool {
        self.has_answered || self.told.0 > self.told.1
    }
}

/// What the worker is at when it makes them.
#[derive(Clone, Copy)]
enum Work {
    /// None is asked for, however long: nothing is expected of it.
    Rest,
    /// As those of [`Phase`]: each picture has all of that time for itself.
    Working(Instant, Duration),
    Waiting(Instant, Duration),
}

impl Work {
    fn due(self, limit: Duration) -> Option<Instant> {
        match self {
            Work::Rest => None,
            Work::Working(since, before) => Some(since + limit.saturating_sub(before)),
            Work::Waiting(since, _) => Some(since + SILENCE),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Idle,
    /// The decoder is at work since then, after having worked so long before.
    Working(Instant, Duration),
    /// It waits for data since then, having worked so long before.
    Waiting(Instant, Duration),
    Fetching,
    /// The card is there, and the worker goes on with what else belongs on it, since the first of these. It was heard of at
    /// the second: a count that goes on is heard of all the time, and until it ends only the count tells of the disk.
    Telling(Instant, Instant),
    /// The content is there; its file was heard of then.
    Watching(Instant),
}

impl Session {
    pub fn new(budget: u64, ask: Ask, tell: Tell, want: Want) -> Session {
        Session {
            budget,
            ask,
            tell,
            moves: None,
            plays: None,
            picture: None,
            want,
            reads: None,
            chosen: None,
            choice: 0,
            run: 0,
            phase: Phase::Idle,
            view: loading(String::new()),
            found: None,
            format: None,
            held: 0,
            shown: 0,
            total: None,
            unit: Unit::Things,
            kind: Fact::Coming,
            icon: None,
        }
    }

    /// One that knows nothing yet, with the same limit and the same ways to ask for more.
    fn anew(&self) -> Session {
        let (ask, tell, want) = (self.ask.clone(), self.tell.clone(), self.want.clone());
        Session::new(self.budget, ask, tell, want)
    }

    pub fn select(&mut self, choice: u64, chosen: Selected, now: Instant) -> Vec<Effect> {
        (self.choice, self.chosen) = (choice, Some(chosen));
        self.begin(None, now)
    }

    /// Looks at the same file again, as it is now. With `fetch` its content is brought here first. The person said so of
    /// what they saw, which was `choice`: if there is another one by now, it was not meant. Nor is another file that took its
    /// name, so what was found goes along; as long as nothing was, there is only to look.
    pub fn again(&mut self, choice: u64, fetch: bool, now: Instant) -> Vec<Effect> {
        if choice != self.choice {
            return Vec::new();
        }
        let seen = self.found.as_ref().map(|(_, mark)| *mark);
        self.begin(seen.filter(|_| fetch), now)
    }

    fn begin(&mut self, fetch: Option<Mark>, now: Instant) -> Vec<Effect> {
        let Some(chosen) = self.chosen.clone() else {
            return Vec::new();
        };
        let run = self.run + 1;
        self.let_go();
        *self = Session {
            run,
            chosen: self.chosen.take(),
            choice: self.choice,
            ..self.anew()
        };
        let mut effects = vec![];
        match chosen {
            Selected::Item {
                name,
                size,
                modified,
            } => {
                let mut card = Card::of(Some(Why::NoFile), About::Item);
                (card.size, card.modified) = (Fact::or_unknown(size), Fact::or_unknown(modified));
                if let Some(extension) = extension(name.as_ref()) {
                    (card.about, card.kind) = (About::File, Fact::Coming);
                    self.phase = Phase::Telling(now, now);
                    effects.push(ask(run, Order::Kind(extension)));
                }
                self.view = loading(visible(&name));
                self.view.state = State::Card(card);
            }
            Selected::Place { place, name } => {
                let (about, order) = match place {
                    Place::Computer => (About::Computer(Vec::new()), Order::Computer),
                    Place::Bin => (About::Bin(Fact::Coming), Order::Bin),
                };
                self.phase = Phase::Telling(now, now);
                self.view = loading(visible(&name));
                let mut card = Card::of(None, about);
                card.kind = Fact::Coming;
                self.view.state = State::Card(card);
                effects.push(ask(run, order));
            }
            Selected::Skipped(name) => {
                self.view = loading(visible(&name));
                self.view.state = State::Card(Card::of(Some(Why::Skipped), About::Item));
            }
            Selected::File(path) | Selected::Folder(path) => {
                let name = path.file_name().unwrap_or(path.as_os_str());
                self.view = loading(visible(&name.to_string_lossy()));
                self.phase = Phase::Working(now, Duration::ZERO);
                let (path, order) = (path.into_os_string(), Order::Look { fetch });
                effects.push(Effect::Start { run, path, order });
            }
        }
        self.view.choice = self.choice;
        // What is seen changes first, whatever the rest takes.
        effects.splice(0..0, [self.show(), Effect::Stop, Effect::Unwatch]);
        effects
    }

    pub fn close(&mut self) -> Vec<Effect> {
        self.let_go();
        *self = Session {
            run: self.run + 1,
            ..self.anew()
        };
        vec![Effect::Stop, Effect::Unwatch]
    }

    fn show(&self) -> Effect {
        Effect::Show(self.view.clone())
    }

    fn reads(&self, run: u64) -> bool {
        run == self.run
            && (self.moves.is_some()
                || self.plays.is_some()
                || self.reads.is_some()
                || matches!(
                    self.phase,
                    Phase::Working(..) | Phase::Waiting(..) | Phase::Fetching | Phase::Telling(..)
                ))
    }

    /// Whether the worker has anything to do.
    /// Whether the worker's memory is to be looked at often, as [`Book::may_grow`] has it.
    pub fn grows(&self) -> bool {
        self.reads.as_ref().is_some_and(|reads| reads.book.grows())
    }

    pub fn is_busy(&self) -> bool {
        if let Some(Plays { play, work }) = &self.plays {
            let going = play.now().going;
            return !matches!(work, Work::Rest) || matches!(going, Going::Plays | Going::Loads);
        }
        let moves = self.moves.as_ref().map(|m| m.work);
        match moves.or(self.reads.as_ref().map(|r| r.work)) {
            Some(work) => !matches!(work, Work::Rest),
            None => self.reads(self.run),
        }
    }

    pub fn said(&mut self, run: u64, said: Said, payload: &[u8], now: Instant) -> Vec<Effect> {
        if !self.reads(run) {
            return Vec::new();
        }
        if self.moves.is_some() {
            return self.moved(said, payload, now);
        }
        if self.plays.is_some() {
            return self.played(said, now);
        }
        if self.reads.is_some() {
            return self.answered(said, payload, now);
        }
        let beside = self.counts() && matches!(said, Said::Kind(_) | Said::Icon(_));
        if let Phase::Telling(_, heard) = &mut self.phase {
            if !beside {
                *heard = now;
            }
            return self.told(said, payload);
        }
        match said {
            Said::Waiting => {
                self.phase = match self.phase {
                    Phase::Working(since, before) => Phase::Waiting(now, before + (now - since)),
                    // To wait on is not to have got anything.
                    Phase::Waiting(..) => self.phase,
                    _ => {
                        self.view.state = State::Loading;
                        self.phase = Phase::Waiting(now, Duration::ZERO);
                        return vec![self.show()];
                    }
                };
            }
            Said::Working => {
                if let Phase::Waiting(_, before) = self.phase {
                    self.phase = Phase::Working(now, before);
                }
            }
            Said::Fetching => {
                self.phase = Phase::Fetching;
                self.view.state = State::Fetching;
                return vec![self.show()];
            }
            Said::Found(mark) => self.found = Some((path_from_bytes(payload), mark)),
            Said::Format(format) => {
                let named = self.extension();
                let other =
                    |f: &Format| named.is_some_and(|e| !f.extensions().contains(&e.as_str()));
                self.view.actual = format.filter(other);
                self.format = format;
            }
            Said::Part { shown, total, unit } => {
                let held = self.held + payload.len() as u64;
                if held > self.budget {
                    return self.too_much(now);
                }
                self.held = held;
                (self.shown, self.total, self.unit) = (shown, total, unit);
                let content = self.content();
                content.parts.push(Arc::from(payload));
                self.phase = Phase::Working(now, Duration::ZERO);
                return vec![self.show()];
            }
            Said::End(end) => {
                let plays = matches!(end, End::Plays { .. }) && !payload.is_empty();
                let held = self.held + payload.len() as u64;
                // It plays without it too.
                if plays && held <= self.budget {
                    self.held = held;
                    self.content().parts.push(Arc::from(payload));
                }
                return self.ended(end, now);
            }
            // The disk takes its time, and this is known without it.
            Said::Kind(_) | Said::Icon(_) => self.kind(said, payload),
            Said::Count(_) | Said::Counted(_) | Said::Drives(_) | Said::Bin(_) | Said::Done => {}
            // Nobody asked for one.
            Said::Strip | Said::Frame(_) | Said::Now { .. } => {}
            Said::Begun(_) | Said::Answer { .. } | Said::Rests => {}
        }
        Vec::new()
    }

    /// More pictures are asked for. The film counts them; whoever has one of another run gets none.
    pub fn next(&mut self, run: u64, more: u32, now: Instant) -> Vec<Effect> {
        let Some(moves) = self.moves.as_mut().filter(|_| run == self.run) else {
            return Vec::new();
        };
        if let Work::Rest = moves.work {
            moves.work = Work::Working(now, Duration::ZERO);
        }
        vec![Effect::Next(more)]
    }

    /// What the worker says of one that moves.
    fn moved(&mut self, said: Said, payload: &[u8], now: Instant) -> Vec<Effect> {
        let (budget, held) = (self.budget, self.held);
        let Some(moves) = &mut self.moves else {
            return Vec::new();
        };
        match (said, moves.work) {
            (Said::Waiting, Work::Working(since, before)) => {
                moves.work = Work::Waiting(now, before + (now - since));
            }
            (Said::Working, Work::Waiting(_, before)) => moves.work = Work::Working(now, before),
            (Said::Strip, _) => {
                moves.bytes += payload.len() as u64;
                if held + moves.film.bytes() + moves.bytes > budget {
                    return self.too_much(now);
                }
                moves.parts.push(payload.into());
            }
            (Said::Frame(shown), _) => {
                let frame = Frame {
                    parts: std::mem::take(&mut moves.parts),
                    time: Duration::from_micros(shown.time),
                    last: shown.last,
                    lost: shown.lost,
                };
                moves.bytes = 0;
                if !moves.film.add(frame) {
                    return self.moved_badly(Reason::Unreadable);
                }
                moves.work = if moves.film.is_waited_for() {
                    Work::Working(now, Duration::ZERO)
                } else {
                    Work::Rest
                };
            }
            (Said::End(end), _) => {
                let (why, changed) = match end {
                    End::Part { why, changed } => (why, changed),
                    End::Failed(why) => (Some(why), false),
                    _ => (None, false),
                };
                self.let_go();
                let mut effects = vec![Effect::Stop];
                effects.extend(why.map(|why| self.log(why)));
                if changed && !self.view.changed {
                    self.view.changed = true;
                    effects.push(self.show());
                }
                return effects;
            }
            _ => {}
        }
        Vec::new()
    }

    /// No more pictures come. The one that is seen stays, and whoever shows it says so.
    fn moved_badly(&mut self, why: Reason) -> Vec<Effect> {
        self.let_go();
        vec![Effect::Stop, self.log(why)]
    }

    /// Nothing more comes of what is there.
    fn let_go(&mut self) {
        if let Some(moves) = self.moves.take() {
            moves.film.end();
        }
        if let Some(plays) = self.plays.take() {
            plays.play.end();
        }
        if let Some(reads) = self.reads.take() {
            reads.book.end(None);
        }
    }

    /// What plays is told to do this. Whoever has one of another run says so in vain.
    pub fn tell(&mut self, run: u64, command: Command, now: Instant) -> Vec<Effect> {
        let Some(plays) = self.plays.as_mut().filter(|_| run == self.run) else {
            return Vec::new();
        };
        if let Work::Rest = plays.work {
            plays.work = Work::Working(now, Duration::ZERO);
        }
        vec![Effect::Play(command)]
    }

    /// What the worker says of one that plays. It may play for as long as it takes, and only does what it is told in time.
    fn played(&mut self, said: Said, now: Instant) -> Vec<Effect> {
        let Some(Plays { play, work }) = &mut self.plays else {
            return Vec::new();
        };
        let done = |play: &Play, before| {
            if play.is_waited_for() {
                Work::Working(now, before)
            } else {
                Work::Rest
            }
        };
        match (said, *work) {
            (Said::Waiting, Work::Rest) => *work = Work::Waiting(now, Duration::ZERO),
            (Said::Waiting, Work::Working(since, before)) => {
                *work = Work::Waiting(now, before + (now - since));
            }
            (Said::Working, Work::Waiting(_, before)) => *work = done(play, before),
            (
                Said::Now {
                    now: state,
                    done: more,
                },
                _,
            ) => {
                let before = play.now().news();
                if !play.heard(state, more) {
                    return self.played_out(Some(Reason::Unreadable));
                }
                if more > 0 {
                    *work = match *work {
                        // What it is told next has its own ten seconds, but no more of the file has come.
                        Work::Waiting(since, _) => Work::Waiting(since, Duration::ZERO),
                        _ => done(play, Duration::ZERO),
                    };
                }
                if before != state.news() {
                    return vec![self.show()];
                }
            }
            (Said::End(End::Unplayable(why)), _) => return self.not_played(Why::Unplayable(why)),
            (Said::End(end), _) => {
                let (why, changed) = match end {
                    End::Part { why, changed } => (why, changed),
                    End::Failed(why) => (Some(why), false),
                    _ => (None, false),
                };
                self.view.changed |= changed;
                return self.played_out(why);
            }
            _ => {}
        }
        Vec::new()
    }

    /// It cannot be played after all: there is nothing to be seen of it.
    fn not_played(&mut self, why: Why) -> Vec<Effect> {
        self.let_go();
        self.card(Some(why), About::File);
        self.complete(Halt::Broken);
        vec![Effect::Stop, Effect::Unwatch, self.show()]
    }

    /// It stops where it is, and what is seen stays.
    fn played_out(&mut self, why: Option<Reason>) -> Vec<Effect> {
        let play = self.plays.as_ref().map(|p| p.play.clone());
        self.let_go();
        if let Some(play) = play {
            let partial = Partial {
                shown: play.now().at,
                total: play.media().length,
                unit: Unit::Time,
                why,
            };
            self.content().partial = Some(partial);
        }
        let mut effects = vec![Effect::Stop, self.show()];
        effects.extend(why.map(|why| self.log(why)));
        effects
    }

    /// Something else is wanted. The book knows what.
    pub fn want(&mut self, run: u64, now: Instant) -> Vec<Effect> {
        let Some(reads) = self.reads.as_mut().filter(|_| run == self.run) else {
            return Vec::new();
        };
        // It is asked as soon as it can be.
        if reads.is_new {
            return Vec::new();
        }
        if matches!(reads.work, Work::Rest) && reads.book.waits() {
            reads.work = Work::Working(now, Duration::ZERO);
        }
        vec![Effect::Want(false)]
    }

    /// What the worker is to be told of that.
    pub fn wanted(&self, is_new: bool) -> Vec<u8> {
        let reads = self.reads.as_ref();
        reads.map_or(Vec::new(), |r| r.book.frame(is_new))
    }

    /// What the worker says of a file that is read as it is looked at.
    fn answered(&mut self, said: Said, payload: &[u8], now: Instant) -> Vec<Effect> {
        let (budget, held) = (self.budget, self.held);
        let Some(reads) = &mut self.reads else {
            return Vec::new();
        };
        match (said, reads.work) {
            (Said::Waiting, Work::Working(since, before)) => {
                reads.work = Work::Waiting(now, before + (now - since));
            }
            (Said::Working, Work::Waiting(_, before)) => reads.work = Work::Working(now, before),
            // The one before it read this file, and not one that took its place.
            (Said::Found(mark), _) if reads.is_new => {
                if self.found.as_ref().is_some_and(|(_, m)| *m != mark) {
                    return self.read_out(None, true);
                }
            }
            (Said::End(End::Opens), _) if reads.is_new => {
                (reads.is_new, reads.work) = (false, Work::Working(now, Duration::ZERO));
                return vec![Effect::Want(true)];
            }
            (Said::Begun(number), _) => {
                reads.at = Some((number, reads.book.asked(number)));
                reads.work = Work::Working(now, Duration::ZERO);
            }
            (Said::Strip, _) => {
                reads.bytes += payload.len() as u64;
                if held + reads.book.bytes() + reads.bytes > budget {
                    return self.too_much(now);
                }
                reads.parts.push(payload.into());
            }
            (Said::Answer { number, keep }, _) => {
                let at = reads.at.take();
                if at.as_ref().map(|(n, _)| *n) != number {
                    return self.read_out(Some(Reason::Unreadable), false);
                }
                let ask = at.and_then(|(_, ask)| ask);
                if let Some(ask) = ask.as_ref().filter(|_| keep) {
                    reads.book.keep(ask.clone());
                }
                let parts = std::mem::take(&mut reads.parts);
                reads.bytes = 0;
                reads.work = Work::Working(now, Duration::ZERO);
                let failed = None;
                let answer = Answer { ask, parts, failed };
                match number {
                    None => {
                        reads.told.0 += 1;
                        reads.book.put(answer);
                    }
                    // Nobody waits for what a new one has to know.
                    Some(0) => {}
                    Some(number) => {
                        reads.has_answered = true;
                        reads.book.put_to(number, answer);
                    }
                }
            }
            // What is wanted since is on its way there.
            (Said::Rests, _) if !reads.book.waits() => reads.work = Work::Rest,
            (Said::End(end), _) => {
                let (why, changed) = match end {
                    End::Part { why, changed } => (why, changed),
                    End::Failed(why) => (Some(why), false),
                    End::Whole { changed } => (None, changed),
                    // It is no longer what it was.
                    _ => (None, true),
                };
                return self.read_out(why, changed);
            }
            _ => {}
        }
        Vec::new()
    }

    /// Nothing more is read. What is seen stays, and whoever shows it says so.
    fn read_out(&mut self, why: Option<Reason>, changed: bool) -> Vec<Effect> {
        if let Some(reads) = self.reads.take() {
            reads.book.end(why);
        }
        let mut effects = vec![Effect::Stop];
        effects.extend(why.map(|why| self.log(why)));
        if changed && !self.view.changed {
            self.view.changed = true;
            effects.push(self.show());
        }
        effects
    }

    /// The worker is of no more use. What it was at has failed, and another one goes on with the rest.
    fn read_badly(&mut self, failed: Failed, why: Reason, now: Instant) -> Vec<Effect> {
        let path = match &self.chosen {
            Some(Selected::File(path) | Selected::Folder(path)) => path.clone().into_os_string(),
            _ => OsString::new(),
        };
        let run = self.run;
        let Some(reads) = &mut self.reads else {
            return Vec::new();
        };
        let at = match reads.at.take() {
            // Without what it has to know it is of no use.
            Some((0, _)) => return self.read_out(Some(why), false),
            None if reads.is_new || !reads.is_of_use() => {
                return self.read_out(Some(why), false);
            }
            at => at,
        };
        reads.parts.clear();
        (reads.bytes, reads.is_new, reads.has_answered) = (0, true, false);
        reads.told = (0, reads.told.0.max(reads.told.1));
        reads.work = Work::Working(now, Duration::ZERO);
        let is_lost = at.is_some_and(|(number, ask)| {
            let (parts, failed) = (Vec::new(), Some(failed));
            reads.book.put_to(number, Answer { ask, parts, failed })
        });
        let order = Order::Look { fetch: None };
        let mut effects = vec![Effect::Stop, Effect::Start { run, path, order }];
        effects.extend(is_lost.then(|| self.log(why)));
        effects
    }

    fn kind(&mut self, said: Said, payload: &[u8]) {
        match said {
            Said::Kind(kind) => self.kind = Fact::or_unknown(kind.map(|k| visible(&k))),
            Said::Icon(side) => self.icon = Picture::new(side, payload),
            _ => {}
        }
    }

    /// What there is on the card besides.
    fn told(&mut self, said: Said, payload: &[u8]) -> Vec<Effect> {
        if matches!(said, Said::Done) {
            return self.finish(Halt::Broken);
        }
        self.kind(said.clone(), payload);
        let State::Card(card) = &mut self.view.state else {
            return Vec::new();
        };
        let before = card.clone();
        if matches!(said, Said::Kind(_) | Said::Icon(_)) {
            (card.kind, card.icon) = (self.kind.clone(), self.icon.clone());
        }
        match (said, &mut card.about) {
            (Said::Count(new), About::Folder(Tree::Counted(count, Counting::Going))) => {
                *count = new
            }
            (Said::Counted(end), About::Folder(tree)) => match (end, &mut *tree) {
                (Err(reason), _) => *tree = Tree::Closed(reason),
                (Ok(halt), Tree::Counted(_, state)) => {
                    *state = halt.map_or(Counting::Whole, Counting::Stopped);
                }
                _ => {}
            },
            (Said::Drives(new), About::Computer(drives)) => *drives = new,
            (Said::Bin(new), About::Bin(bin)) => *bin = Fact::or_unknown(new),
            _ => {}
        }
        if *card == before {
            Vec::new()
        } else {
            vec![self.show()]
        }
    }

    /// Nothing more is told: what is missing will be. `why` is why, for a count that is not at its end.
    fn finish(&mut self, why: Halt) -> Vec<Effect> {
        let before = match &self.view.state {
            State::Card(card) => Some(card.clone()),
            _ => None,
        };
        self.complete(why);
        let is_same = match (&self.view.state, &before) {
            (State::Card(card), Some(before)) => card == before,
            _ => true,
        };
        let shown = (!is_same).then(|| self.show());
        shown.into_iter().chain([Effect::Stop]).collect()
    }

    fn complete(&mut self, why: Halt) {
        self.phase = Phase::Idle;
        let State::Card(card) = &mut self.view.state else {
            return;
        };
        card.kind.end();
        match &mut card.about {
            About::Folder(Tree::Counted(_, state @ Counting::Going)) => {
                *state = Counting::Stopped(why);
            }
            About::Computer(drives) => drives.iter_mut().for_each(|d| d.space.end()),
            About::Bin(bin) => bin.end(),
            _ => {}
        }
    }

    fn counts(&self) -> bool {
        let State::Card(card) = &self.view.state else {
            return false;
        };
        matches!(card.about, About::Folder(Tree::Counted(_, Counting::Going)))
    }

    fn content(&mut self) -> &mut Content {
        if !matches!(self.view.state, State::Content(_)) {
            self.view.state = State::Content(Content {
                coming: true,
                format: self.format,
                ..Content::default()
            });
        }
        match &mut self.view.state {
            State::Content(content) => content,
            _ => unreachable!("set above"),
        }
    }

    /// The extension of the file itself, or of the name chosen while no more is known.
    fn extension(&self) -> Option<String> {
        match (&self.found, &self.chosen) {
            (Some((path, _)), _) => extension(PathBuf::from(path).file_name()?),
            (None, Some(Selected::File(path))) => extension(path.file_name()?),
            _ => None,
        }
    }

    fn ended(&mut self, end: End, now: Instant) -> Vec<Effect> {
        let mut about = About::File;
        let why = match end {
            End::Whole { changed } => return self.content_ended(None, changed, now),
            End::Part { why, changed } => {
                return self.content_ended(Some(self.part(why)), changed, now);
            }
            End::Moves { time, changed } => {
                let film = Film::new(self.run, Duration::from_micros(time), self.ask.clone());
                self.content().film = Some(film.clone());
                self.moves = Some(Moves {
                    film,
                    parts: Vec::new(),
                    bytes: 0,
                    work: Work::Rest,
                });
                return self.content_ended(None, changed, now);
            }
            End::Plays { media, .. } => {
                let play = Play::new(self.run, media, self.picture.take(), self.tell.clone());
                self.content().play = Some(play.clone());
                let work = Work::Rest;
                self.plays = Some(Plays { play, work });
                return self.content_ended(None, false, now);
            }
            End::Opens => {
                let book = Book::new(self.run, self.want.clone());
                self.content().book = Some(book.clone());
                self.reads = Some(Reads {
                    book,
                    parts: Vec::new(),
                    bytes: 0,
                    work: Work::Working(now, Duration::ZERO),
                    at: None,
                    is_new: false,
                    has_answered: false,
                    told: (0, 0),
                });
                return self.content_ended(None, false, now);
            }
            End::Failed(reason) => {
                if let State::Content(_) = self.view.state {
                    return self.failed(reason, now);
                }
                self.no_content(reason);
                self.phase = Phase::Telling(now, now);
                return vec![self.show(), self.log(reason)];
            }
            End::Online => Some(Why::Online),
            End::Elsewhere(target) => Some(Why::Elsewhere(target)),
            End::Shortcut(aim) => {
                about = About::Shortcut(aim);
                Some(Why::Shortcut)
            }
            End::Folder {
                modified,
                network,
                online,
            } => {
                about = About::Folder(match (network, online) {
                    (true, _) => Tree::Far,
                    (_, true) => Tree::Online,
                    _ => Tree::Counted(Count::default(), Counting::Going),
                });
                self.card(None, about);
                if let State::Card(card) = &mut self.view.state {
                    card.modified = Fact::or_unknown(modified);
                }
                self.phase = Phase::Telling(now, now);
                return vec![self.show()];
            }
            End::Drive(drive) => {
                about = About::Drive(drive);
                None
            }
            End::NoDrive { kind, why } => {
                let (name, space) = (self.view.name.clone(), Fact::Unknown);
                let drive = Drive { name, kind, space };
                self.card(Some(Why::Drive(why)), About::Drive(drive));
                self.phase = Phase::Telling(now, now);
                return vec![self.show(), self.log(why)];
            }
            End::Empty => Some(Why::Empty),
            End::Unsupported => Some(Why::Unsupported(self.format)),
            End::Encoding => Some(Why::Encoding),
            End::NoText => Some(Why::NoText),
            End::Unplayable(why) => Some(Why::Unplayable(why)),
            End::Protected => Some(Why::Protected),
            End::Closed(closed) => Some(Why::Closed(closed)),
            End::NoSupport => Some(match self.format {
                Some(format) => Why::NoSupport(format),
                None => Why::Unsupported(None),
            }),
        };
        self.card(why, about);
        self.phase = Phase::Telling(now, now);
        vec![self.show()]
    }

    fn card(&mut self, why: Option<Why>, about: About) {
        let mark = self.found.as_ref().map(|(_, mark)| mark);
        let modified = mark.map(|m| m.modified).filter(|&m| m != 0);
        self.view.state = State::Card(Card {
            why,
            about,
            kind: self.kind.clone(),
            icon: self.icon.clone(),
            size: Fact::or_unknown(mark.map(|m| m.size)),
            modified: Fact::or_unknown(modified),
        });
    }

    /// What there is so far is all, for this reason.
    fn part(&self, why: Option<Reason>) -> Partial {
        Partial {
            shown: self.shown,
            total: self.total,
            unit: self.unit,
            why,
        }
    }

    fn content_ended(
        &mut self,
        partial: Option<Partial>,
        changed: bool,
        now: Instant,
    ) -> Vec<Effect> {
        let why = partial.and_then(|p| p.why);
        let content = self.content();
        (content.partial, content.coming) = (partial, false);
        self.view.changed |= changed;
        self.phase = Phase::Watching(now);
        let mut effects = vec![self.show()];
        // What moves is made as it is seen, some is read so, and what plays is played by its worker.
        let is_done = self.moves.is_none() && self.plays.is_none() && self.reads.is_none();
        effects.extend(is_done.then_some(Effect::Stop));
        effects.extend(why.map(|why| self.log(why)));
        if let Some((path, mark)) = self.found.clone() {
            let run = self.run;
            effects.push(Effect::Watch { run, path, mark });
        }
        effects
    }

    /// Nothing more comes, for this reason: what is there already stays.
    fn failed(&mut self, reason: Reason, now: Instant) -> Vec<Effect> {
        if let State::Content(_) = self.view.state {
            return self.content_ended(Some(self.part(Some(reason))), false, now);
        }
        self.no_content(reason);
        self.complete(Halt::Broken);
        vec![self.show(), Effect::Stop, self.log(reason)]
    }

    fn no_content(&mut self, reason: Reason) {
        let about = match self.chosen {
            Some(Selected::Folder(_)) => About::Item,
            _ => About::File,
        };
        self.card(Some(Why::Failed(reason)), about);
    }

    fn log(&self, reason: Reason) -> Effect {
        Effect::Log(Problem {
            extension: self.extension(),
            size: self.found.as_ref().map(|(_, mark)| mark.size),
            reason,
        })
    }

    /// The worker ended without a word: its file broke it.
    pub fn broke(&mut self, run: u64, now: Instant) -> Vec<Effect> {
        if !self.reads(run) {
            return Vec::new();
        }
        if self.moves.is_some() {
            return self.moved_badly(Reason::Unreadable);
        }
        if self.plays.is_some() {
            return self.played_out(Some(Reason::Unreadable));
        }
        if self.reads.is_some() {
            return self.read_badly(Failed::Broke, Reason::Unreadable, now);
        }
        if let Phase::Telling(..) = self.phase {
            return self.finish(Halt::Broken);
        }
        self.failed(self.broken(), now)
    }

    fn broken(&self) -> Reason {
        match self.phase {
            Phase::Fetching => Reason::DownloadFailed,
            _ => Reason::Unreadable,
        }
    }

    /// How much memory the worker has in use.
    pub fn uses(&mut self, run: u64, memory: u64, now: Instant) -> Vec<Effect> {
        let moves = self.moves.as_ref();
        let moves = moves.map_or(0, |m| m.film.bytes() + m.bytes);
        let reads = self.reads.as_ref();
        let reads = reads.map_or(0, |r| r.book.bytes() + r.bytes);
        if !self.reads(run) || memory + self.held + moves + reads <= self.room() {
            return Vec::new();
        }
        if let Phase::Telling(..) = self.phase {
            return self.finish(Halt::Broken);
        }
        self.too_much(now)
    }

    fn room(&self) -> u64 {
        match self.plays {
            Some(_) => self.budget.max(PLAYS),
            None => self.budget,
        }
    }

    fn too_much(&mut self, now: Instant) -> Vec<Effect> {
        let limit = Limit::Memory(self.room());
        let size = self.found.as_ref().map_or(0, |(_, mark)| mark.size);
        let why = Reason::TooLarge { size, limit };
        if self.moves.is_some() {
            return self.moved_badly(why);
        }
        if self.plays.is_some() {
            let mut effects = self.not_played(Why::Failed(why));
            effects.push(self.log(why));
            return effects;
        }
        if self.reads.is_some() {
            return self.read_badly(Failed::Memory, why, now);
        }
        self.failed(why, now)
    }

    pub fn looked(&mut self, run: u64, look: Look, now: Instant) -> Vec<Effect> {
        let Phase::Watching(at) = &mut self.phase else {
            return Vec::new();
        };
        if run != self.run {
            return Vec::new();
        }
        *at = now;
        let was = (self.view.gone, self.view.changed);
        self.view.gone = look == Look::Gone;
        self.view.changed |= look == Look::Changed;
        if was == (self.view.gone, self.view.changed) {
            return Vec::new();
        }
        // The rest of it would be another one's.
        if self.plays.is_some() && look != Look::Same {
            return self.played_out(None);
        }
        let mut effects = vec![self.show()];
        // What comes would not go with what is seen, and whoever changes it has it for themselves.
        if self.reads.is_some() {
            effects.extend(self.read_out(None, false));
        }
        effects
    }

    /// When [`Session::tick`] has something to say though nothing happens.
    pub fn due(&self) -> Option<Instant> {
        let work = self.moves.as_ref().map(|m| m.work);
        let work = work.or(self.plays.as_ref().map(|p| p.work));
        let next = work.and_then(|w| w.due(WORK));
        let reads = self.reads.as_ref().and_then(Reads::due);
        let phase = match self.phase {
            Phase::Working(since, before) => Some(since + WORK.saturating_sub(before)),
            Phase::Waiting(since, _) => Some(since + SILENCE),
            Phase::Telling(since, heard) => {
                let end = self.counts().then_some(since + COUNT);
                Some(end.map_or(heard + SILENCE, |end| end.min(heard + SILENCE)))
            }
            Phase::Watching(at) if self.is_network() && !self.view.gone => Some(at + UNHEARD),
            _ => None,
        };
        phase.into_iter().chain(next).chain(reads).min()
    }

    fn is_network(&self) -> bool {
        self.found.as_ref().is_some_and(|(_, mark)| mark.network)
    }

    pub fn tick(&mut self, now: Instant) -> Vec<Effect> {
        if self.due().is_none_or(|due| now < due) {
            return Vec::new();
        }
        if let Some(moves) = &self.moves {
            match moves.work {
                Work::Working(..) if moves.work.due(WORK) <= Some(now) => {
                    return self.moved_badly(Reason::Unreadable);
                }
                Work::Waiting(..) if moves.work.due(WORK) <= Some(now) => {
                    return self.moved_badly(Reason::TimedOut);
                }
                _ => {}
            }
        }
        if let Some(plays) = &self.plays {
            match plays.work {
                Work::Working(..) if plays.work.due(WORK) <= Some(now) => {
                    return self.played_out(Some(Reason::Unreadable));
                }
                Work::Waiting(..) if plays.work.due(WORK) <= Some(now) => {
                    return self.played_out(Some(Reason::TimedOut));
                }
                // Its file is out of reach.
                _ => {
                    self.view.gone = true;
                    return self.played_out(None);
                }
            }
        }
        if let Some(reads) = self
            .reads
            .as_ref()
            .filter(|r| r.due().is_some_and(|d| d <= now))
        {
            return match reads.work {
                Work::Waiting(..) => self.read_out(Some(Reason::TimedOut), false),
                _ => self.read_badly(Failed::Late, Reason::Unreadable, now),
            };
        }
        match self.phase {
            Phase::Working(..) => self.failed(Reason::Unreadable, now),
            Phase::Waiting(..) => self.failed(Reason::TimedOut, now),
            Phase::Telling(since, _) if self.counts() && now >= since + COUNT => {
                self.finish(Halt::Time)
            }
            Phase::Telling(..) => self.finish(Halt::Silence),
            _ => {
                self.view.gone = true;
                vec![self.show()]
            }
        }
    }
}

fn ask(run: u64, order: Order) -> Effect {
    let path = OsString::new();
    Effect::Start { run, path, order }
}

fn loading(name: String) -> View {
    View {
        choice: 0,
        name,
        state: State::Loading,
        actual: None,
        changed: false,
        gone: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::Action;
    use crate::worker::path_to_bytes;
    use std::ffi::OsStr;

    const PATH: &str = r"\\?\C:\a\b.jpg";

    /// A session and the time.
    struct Test {
        session: Session,
        now: Instant,
    }

    impl Test {
        fn new() -> Test {
            let (tell, want) = (Arc::new(|_, _| {}), Arc::new(|_| {}));
            let session = Session::new(1_000, Arc::new(|_, _| {}), tell, want);
            let now = Instant::now();
            Test { session, now }
        }

        fn select(path: &str) -> Test {
            let mut test = Test::new();
            test.choose(path);
            test
        }

        fn choose(&mut self, path: &str) -> Vec<Effect> {
            let choice = self.session.choice + 1;
            let file = Selected::File(path.into());
            self.session.select(choice, file, self.now)
        }

        fn found(network: bool) -> Test {
            let mut test = Test::select(PATH);
            let mark = Mark {
                size: 7,
                network,
                ..Mark::default()
            };
            let path = path_to_bytes(OsStr::new(PATH));
            let run = test.session.run;
            test.session.said(run, Said::Found(mark), &path, test.now);
            test
        }

        fn say(&mut self, said: Said) -> Vec<Effect> {
            self.session.said(self.session.run, said, b"part", self.now)
        }

        fn part(&mut self) -> Vec<Effect> {
            let (shown, total, unit) = (4, Some(9), Unit::Bytes);
            self.say(Said::Part { shown, total, unit })
        }

        fn pass(&mut self, seconds: f32) -> Vec<Effect> {
            self.now += Duration::from_secs_f32(seconds);
            self.session.tick(self.now)
        }

        fn why(&self) -> Option<Why> {
            match &self.session.view.state {
                State::Card(card) => card.why.clone(),
                _ => None,
            }
        }

        fn card(&self) -> &Card {
            match &self.session.view.state {
                State::Card(card) => card,
                state => panic!("{state:?}"),
            }
        }

        /// A folder that is being counted.
        fn folder() -> Test {
            let mut test = Test::new();
            let folder = Selected::Folder(r"\?\C:.jpg".into());
            test.session.select(1, folder, test.now);
            test.say(Said::End(End::Folder {
                modified: Some(5),
                network: false,
                online: false,
            }));
            test
        }

        /// Counts on for so long, a step every 200 ms.
        fn count(&mut self, seconds: u32) -> bool {
            for _ in 0..seconds * 5 {
                let count = Count {
                    files: self.tree().0.files + 1,
                    ..Count::default()
                };
                self.say(Said::Count(count));
                if !self.pass(0.2).is_empty() {
                    return false;
                }
            }
            true
        }

        fn tree(&self) -> (Count, Counting) {
            match self.card().about {
                About::Folder(Tree::Counted(count, counting)) => (count, counting),
                ref about => panic!("{about:?}"),
            }
        }

        fn partial(&self) -> Option<Partial> {
            match &self.session.view.state {
                State::Content(content) => content.partial,
                _ => None,
            }
        }
    }

    fn failed(reason: Reason) -> Option<Why> {
        Some(Why::Failed(reason))
    }

    #[test]
    fn a_file_is_loading_before_anything_is_started() {
        let mut test = Test::new();
        let effects = test.choose(PATH);
        assert!(matches!(&effects[0], Effect::Show(v) if v.state == State::Loading));
        assert_eq!(effects.len(), 4);
        assert!(matches!(&effects[3], Effect::Start { run: 1, .. }));
    }

    #[test]
    fn what_is_said_of_one_file_is_not_done_to_the_next() {
        let mut test = Test::select(PATH);
        let old = test.session.view.choice;
        test.choose(r"\\?\C:\a\other.jpg");
        assert_eq!(test.session.again(old, true, test.now), []);
        let new = test.session.view.choice;
        let effects = test.session.again(new, true, test.now);
        let fetches = |e: &Effect| {
            matches!(
                e,
                Effect::Start {
                    order: Order::Look { fetch: Some(_) },
                    ..
                }
            )
        };
        assert!(!effects.iter().any(fetches), "nothing was seen of it yet");
        let mark = Mark {
            size: 7,
            ..Mark::default()
        };
        test.say(Said::Found(mark));
        test.say(Said::End(End::Online));
        let effects = test.session.again(new, true, test.now);
        let order = Order::Look { fetch: Some(mark) };
        let this = |e: &Effect| matches!(e, Effect::Start { order: o, .. } if *o == order);
        assert!(effects.iter().any(this));
        // It is the same choice still.
        assert_eq!(test.session.view.choice, new);
    }

    #[test]
    fn content_over_the_budget_is_not_kept_however_fast_it_comes() {
        let mut test = Test::found(false);
        for _ in 0..250 {
            test.part();
        }
        assert_eq!(test.partial(), None);
        let effects = test.part();
        assert!(effects.contains(&Effect::Stop));
        let why = test.partial().and_then(|p| p.why);
        assert!(matches!(why, Some(Reason::TooLarge { .. })), "{why:?}");
        test.say(Said::End(End::Whole { changed: false }));
        let State::Content(content) = &test.session.view.state else {
            panic!()
        };
        assert_eq!(content.parts.len(), 250);
        assert!(content.partial.is_some());
    }

    /// One whose first picture is there, and how many were asked for.
    fn moving() -> (Test, Film) {
        let mut test = Test::found(false);
        test.part();
        let effects = test.say(Said::End(End::Moves {
            time: 20_000,
            changed: false,
        }));
        assert!(!effects.contains(&Effect::Stop), "its worker is needed");
        let State::Content(content) = &test.session.view.state else {
            panic!("no content");
        };
        let film = content.film.clone().unwrap();
        assert!(!content.coming && film.time() == Duration::from_millis(20));
        (test, film)
    }

    /// One that is read as it is looked at, and what it was asked for so far.
    fn reading() -> (Test, Book) {
        let mut test = Test::found(false);
        test.part();
        let effects = test.say(Said::End(End::Opens));
        assert!(!effects.contains(&Effect::Stop), "its worker is needed");
        let State::Content(content) = &test.session.view.state else {
            panic!("no content");
        };
        let book = content.book.clone().unwrap();
        assert!(!content.coming && test.session.is_busy());
        assert_eq!(test.say(Said::Rests), []);
        assert!(!test.session.is_busy());
        (test, book)
    }

    fn wish(name: &str) -> Wish {
        Wish::new(name.as_bytes())
    }

    fn answer(number: u64) -> Said {
        Said::Answer {
            number: Some(number),
            keep: false,
        }
    }

    impl Test {
        fn want(&mut self, book: &Book, all: &[&str]) -> Vec<Effect> {
            book.want(all.iter().map(|a| wish(a)).collect());
            self.session.want(self.session.run, self.now)
        }

        /// The worker that took the place of another has the same file.
        fn found_again(&mut self) -> Vec<Effect> {
            let mark = self.session.found.as_ref().unwrap().1;
            assert_eq!(self.say(Said::Found(mark)), []);
            assert_eq!(self.part(), [], "it is there already");
            self.say(Said::End(End::Opens))
        }
    }

    fn is_another(effects: &[Effect], test: &Test) -> bool {
        let run = test.session.run;
        effects.starts_with(&[
            Effect::Stop,
            Effect::Start {
                run,
                path: PATH.into(),
                order: Order::Look { fetch: None },
            },
        ])
    }

    #[test]
    fn what_is_asked_for_has_eight_seconds_and_another_worker_goes_on_with_the_rest() {
        let (mut test, book) = reading();
        assert_eq!(test.pass(1_000.0), [], "nothing is expected of it");
        assert_eq!(test.want(&book, &["a", "b"]), [Effect::Want(false)]);
        assert!(test.session.is_busy());
        test.say(Said::Begun(1));
        assert_eq!(test.pass(7.9), []);
        test.say(Said::Waiting);
        assert_eq!(test.pass(7.9), [], "that is the disk's");
        test.say(Said::Working);
        let effects = test.pass(0.2);
        assert!(is_another(&effects, &test));
        assert!(matches!(effects[2], Effect::Log(_)));
        let late = book.next().unwrap();
        assert_eq!(
            (late.ask, late.failed),
            (Some(wish("a")), Some(Failed::Late))
        );
        // What is wanted meanwhile is asked once it has opened the file.
        assert_eq!(test.want(&book, &["b", "c"]), []);
        assert_eq!(test.found_again(), [Effect::Want(true)]);
        test.say(Said::Begun(2));
        test.say(Said::Strip);
        test.say(answer(2));
        let answer = book.next().unwrap();
        assert_eq!((answer.ask, answer.parts.len()), (Some(wish("b")), 1));
        assert_eq!(test.partial(), None);
        // It says so before it has heard of the last one.
        test.say(Said::Rests);
        assert!(test.session.is_busy());
    }

    #[test]
    fn the_time_of_the_disk_and_that_of_the_work_are_counted_each_for_itself() {
        let (mut test, book) = reading();
        test.want(&book, &["a"]);
        test.say(Said::Begun(1));
        // A minute at the disk, and four seconds of work.
        for _ in 0..10 {
            assert_eq!(test.pass(0.4), []);
            test.say(Said::Waiting);
            assert_eq!(test.pass(6.0), []);
            test.say(Said::Working);
        }
        assert_eq!(test.pass(3.9), []);
        let effects = test.pass(0.2);
        assert!(is_another(&effects, &test));
        assert_eq!(book.next().unwrap().failed, Some(Failed::Late));
        assert_eq!(book.is_over(), None, "the disk has answered each time");
    }

    #[test]
    fn what_nobody_wants_any_more_does_not_hold_up_the_rest_for_long() {
        let (mut test, book) = reading();
        test.want(&book, &["a"]);
        test.say(Said::Begun(1));
        test.pass(2.0);
        assert_eq!(test.pass(2.0), []);
        test.want(&book, &["b"]);
        let effects = test.pass(0.0);
        assert!(is_another(&effects, &test));
        assert_eq!(effects.len(), 2, "nothing is wrong with it");
        assert_eq!(book.next(), None);
        assert_eq!(book.wanted(), [wish("b")]);
    }

    #[test]
    fn nobody_goes_on_with_what_nobody_wants_any_more() {
        let (mut test, book) = reading();
        test.want(&book, &["a"]);
        test.say(Said::Begun(1));
        assert_eq!(test.pass(3.0), []);
        test.want(&book, &[]);
        let effects = test.pass(0.0);
        assert!(is_another(&effects, &test));
        assert_eq!(effects.len(), 2, "nothing is wrong with it");
        // The one that takes its place has nothing to do.
        assert_eq!(test.found_again(), [Effect::Want(true)]);
        test.say(Said::Rests);
        assert_eq!(test.pass(1_000.0), []);
        // What is nearly done by then is not given up.
        test.want(&book, &["b"]);
        test.say(Said::Begun(2));
        test.want(&book, &[]);
        assert_eq!(test.pass(0.9), []);
        test.say(answer(2));
        assert_eq!(book.next(), None);
        test.say(Said::Rests);
        assert_eq!(test.pass(1_000.0), []);
    }

    #[test]
    fn a_worker_that_is_of_no_use_is_not_started_again_and_again() {
        let (mut test, book) = reading();
        test.want(&book, &["a"]);
        test.say(Said::Begun(1));
        let run = test.session.run;
        assert!(is_another(&test.session.broke(run, test.now), &test));
        assert_eq!(book.next().unwrap().failed, Some(Failed::Broke));
        let effects = test.session.broke(run, test.now);
        assert_eq!(effects[0], Effect::Stop);
        assert!(!effects.iter().any(|e| matches!(e, Effect::Start { .. })));
        assert_eq!(book.is_over(), Some(Some(Reason::Unreadable)));
        assert!(matches!(test.session.view.state, State::Content(_)));
    }

    #[test]
    fn a_worker_that_gets_no_further_than_the_one_before_is_the_last() {
        let (mut test, book) = reading();
        let run = test.session.run;
        let news = || Said::Answer {
            number: None,
            keep: false,
        };
        test.say(news());
        assert!(is_another(&test.session.broke(run, test.now), &test));
        test.found_again();
        // One more than that one.
        test.say(news());
        test.say(news());
        assert!(is_another(&test.session.broke(run, test.now), &test));
        test.found_again();
        test.say(news());
        test.say(news());
        assert_eq!(book.is_over(), None);
        assert_eq!(test.session.broke(run, test.now)[0], Effect::Stop);
        while book.next().is_some() {}
        assert_eq!(book.is_over(), Some(Some(Reason::Unreadable)));
    }

    #[test]
    fn what_became_of_one_is_not_said_of_the_same_that_was_asked_for_later() {
        let (mut test, book) = reading();
        test.want(&book, &["a"]);
        test.say(Said::Begun(1));
        test.want(&book, &[]);
        test.want(&book, &["a"]);
        let run = test.session.run;
        assert!(is_another(&test.session.broke(run, test.now), &test));
        assert_eq!((book.next(), book.wanted()), (None, vec![wish("a")]));
        test.found_again();
        test.say(Said::Begun(2));
        test.say(answer(2));
        assert_eq!(book.next().unwrap().failed, None);
    }

    #[test]
    fn the_next_worker_is_told_the_key_first_and_nobody_hears_of_its_answer() {
        let (mut test, book) = reading();
        test.want(&book, &["key", "a"]);
        test.say(Said::Begun(1));
        test.say(Said::Answer {
            number: Some(1),
            keep: true,
        });
        assert!(book.next().is_some());
        test.say(Said::Begun(2));
        let run = test.session.run;
        // Too much memory, which counts what came of it.
        assert_eq!(test.session.uses(run, 900, test.now), []);
        assert!(is_another(&test.session.uses(run, 1_001, test.now), &test));
        assert_eq!(book.next().unwrap().failed, Some(Failed::Memory));
        assert_eq!(test.found_again(), [Effect::Want(true)]);
        let frame = test.session.wanted(true);
        assert!(frame.ends_with(b"key") && test.session.wanted(false).is_empty());
        test.say(Said::Begun(0));
        test.say(Said::Strip);
        test.say(answer(0));
        assert_eq!((book.next(), book.bytes()), (None, 0));
        // Without it nothing else would be of use.
        test.say(Said::Begun(0));
        test.pass(8.1);
        assert!(book.is_over().is_some());
        assert!(test.session.wanted(true).is_empty(), "it is not kept");
    }

    #[test]
    fn another_file_is_not_read_in_the_place_of_the_one_that_is_seen() {
        for look in [Look::Changed, Look::Gone] {
            let (mut test, book) = reading();
            test.want(&book, &["a"]);
            let effects = test.session.looked(test.session.run, look, test.now);
            assert!(effects.contains(&Effect::Stop));
            assert_eq!(book.is_over(), Some(None));
        }
        let (mut test, book) = reading();
        test.want(&book, &["a", "b"]);
        test.say(Said::Begun(1));
        test.pass(8.1);
        // It took the name since.
        let effects = test.say(Said::Found(Mark {
            size: 8,
            ..Mark::default()
        }));
        assert!(effects.contains(&Effect::Stop) && test.session.view.changed);
        assert!(book.next().is_some());
        assert_eq!(book.is_over(), Some(None));
        // And the disk is asked for nothing any more.
        let (mut test, book) = reading();
        test.want(&book, &["a"]);
        test.say(Said::Begun(1));
        test.say(Said::Waiting);
        test.pass(8.1);
        assert_eq!(book.is_over(), Some(Some(Reason::TimedOut)));
        let (mut test, book) = reading();
        test.want(&book, &["a"]);
        test.session.close();
        assert_eq!(book.is_over(), Some(None));
    }

    impl Test {
        fn next(&mut self, film: &Film, most: u32) -> Vec<Effect> {
            film.want(most);
            self.session.next(self.session.run, most, self.now)
        }

        fn frame(&mut self) -> Vec<Effect> {
            let mut effects = self.say(Said::Strip);
            effects.extend(self.say(Said::Frame(crate::worker::Shown::default())));
            effects
        }
    }

    #[test]
    fn what_moves_has_ten_seconds_for_each_picture_and_any_time_in_between() {
        let (mut test, film) = moving();
        assert!(!test.session.is_busy() && test.session.due().is_none());
        assert!(test.pass(1_000.0).is_empty(), "nobody asked for any");
        for _ in 0..3 {
            assert_eq!(test.next(&film, 1), [Effect::Next(1)]);
            assert!(test.session.is_busy());
            assert!(test.pass(9.0).is_empty());
            assert!(test.frame().is_empty());
            assert!(!test.session.is_busy());
            assert_eq!(film.next().unwrap().parts.len(), 1);
            assert!(test.pass(60.0).is_empty());
        }
        // The disk has eight.
        test.next(&film, 1);
        test.say(Said::Waiting);
        assert!(test.pass(7.0).is_empty());
        test.say(Said::Working);
        test.say(Said::Waiting);
        let effects = test.pass(8.0);
        assert!(effects.contains(&Effect::Stop) && film.is_over());
        // What is seen stays as it is.
        assert!(!effects.iter().any(|e| matches!(e, Effect::Show(_))));
        assert_eq!(test.partial(), None);

        let (mut test, film) = moving();
        test.next(&film, 2);
        assert!(test.pass(9.0).is_empty());
        test.frame();
        assert!(test.pass(9.0).is_empty(), "the second has its own ten");
        assert!(test.pass(1.0).contains(&Effect::Stop));
        assert!(!film.is_over(), "one is there still");
        assert!(film.next().is_some() && film.is_over());
    }

    #[test]
    fn what_moves_is_still_watched_and_ends_with_its_file() {
        let (mut test, film) = moving();
        let run = test.session.run;
        let effects = test.session.looked(run, Look::Gone, test.now);
        assert!(matches!(&effects[..], [Effect::Show(view)] if view.gone));
        assert!(!film.is_over());
        // One it has nothing more of.
        test.next(&film, 1);
        let reason = Reason::NotFound;
        assert!(test.say(Said::End(End::Failed(reason))).len() == 2 && film.is_over());
        for how in 0..3 {
            let (mut test, film) = moving();
            let run = test.session.run;
            film.want(1);
            match how {
                0 => drop(test.choose("b")),
                1 => drop(test.session.close()),
                _ => assert!(test.session.broke(run, test.now).contains(&Effect::Stop)),
            }
            assert!(film.is_over(), "{how}");
            assert!(test.session.next(run, 1, test.now).is_empty());
        }
    }

    #[test]
    fn pictures_that_were_not_asked_for_or_are_too_many_end_it() {
        let (mut test, film) = moving();
        assert!(test.frame().contains(&Effect::Stop) && film.is_over());
        // As much as there is room for beside the first one, which is 4 long, and then a little more.
        let (mut test, film) = moving();
        let run = test.session.run;
        test.next(&film, 2);
        let mut part = |length| {
            let part = vec![0; length];
            test.session.said(run, Said::Strip, &part, test.now)
        };
        assert!(part(996).is_empty());
        assert!(part(1).contains(&Effect::Stop) && film.is_over());
        // One that is seen counts as long as it is, and no longer.
        let (mut test, film) = moving();
        let run = test.session.run;
        for _ in 0..50 {
            test.next(&film, 1);
            assert!(test
                .session
                .said(run, Said::Strip, &[0; 400], test.now)
                .is_empty());
            assert!(test
                .say(Said::Frame(crate::worker::Shown::default()))
                .is_empty());
            assert!(film.next().is_some());
        }
        assert!(test.session.uses(run, 596, test.now).is_empty());
        assert!(test
            .session
            .uses(run, 597, test.now)
            .contains(&Effect::Stop));
    }

    /// One that is ready to play.
    fn playing(network: bool) -> (Test, Play) {
        let (test, play, parts) = playing_with(network, b"");
        assert_eq!(parts, 0);
        (test, play)
    }

    fn playing_with(network: bool, with: &[u8]) -> (Test, Play, usize) {
        let mut test = Test::found(network);
        let media = crate::play::Media {
            length: Some(9_000_000),
            ..Default::default()
        };
        let picture = None;
        let said = Said::End(End::Plays { media, picture });
        let effects = test.session.said(test.session.run, said, with, test.now);
        assert!(!effects.contains(&Effect::Stop), "its worker is needed");
        let State::Content(content) = &test.session.view.state else {
            panic!("no content");
        };
        let play = content.play.clone().unwrap();
        assert!(!content.coming && content.partial.is_none());
        let parts = content.parts.len();
        (test, play, parts)
    }

    #[test]
    fn what_goes_with_what_plays_is_there_with_it_or_not_at_all() {
        assert_eq!(playing_with(false, b"cover").2, 1);
        // It plays all the same.
        let budget = Test::new().session.budget as usize;
        assert_eq!(playing_with(false, &vec![0; budget + 1]).2, 0);
    }

    impl Test {
        fn tell(&mut self, play: &Play, command: Command) -> Vec<Effect> {
            play.tell(command);
            self.session.tell(self.session.run, command, self.now)
        }

        fn at(&mut self, seconds: u64, going: Going, done: u32) -> Vec<Effect> {
            let (at, speed) = (seconds * 1_000_000, 100);
            let now = crate::play::Now {
                at,
                going,
                speed,
                ..Default::default()
            };
            self.say(Said::Now { now, done })
        }

        /// It ended there, and is seen still.
        fn is_out(&self, play: &Play, effects: &[Effect], why: Option<Reason>) {
            assert!(play.is_over() && effects[0] == Effect::Stop, "{effects:?}");
            let partial = self.partial().unwrap();
            assert_eq!((partial.why, partial.unit), (why, Unit::Time));
            assert_eq!(partial.total, Some(9_000_000));
            assert!(!self.session.reads(self.session.run));
        }
    }

    #[test]
    fn what_plays_does_so_for_as_long_as_it_takes_and_what_it_is_told_in_time() {
        let (mut test, play) = playing(false);
        assert!(!test.session.is_busy() && test.session.due().is_none());
        assert_eq!(
            test.tell(&play, Command::Play),
            [Effect::Play(Command::Play)]
        );
        assert!(test.pass(9.0).is_empty());
        assert!(matches!(
            &test.at(0, Going::Plays, 1)[..],
            [Effect::Show(_)]
        ));
        for n in 1..100 {
            assert!(test.session.is_busy() && test.pass(60.0).is_empty());
            assert!(test.at(n, Going::Plays, 0).is_empty(), "only news is shown");
        }
        // So is what is missing of it, and that it is not heard any more.
        let mut now = play.now();
        for is_short in [true, false] {
            (now.short, now.unheard) = (now.short || is_short, !is_short);
            let effects = test.say(Said::Now { now, done: 0 });
            assert!(matches!(&effects[..], [Effect::Show(_)]));
            assert!(test.say(Said::Now { now, done: 0 }).is_empty());
        }
        // Each of these has its own ten seconds.
        test.tell(&play, Command::Seek(1));
        test.tell(&play, Command::Seek(2));
        assert!(test.pass(9.0).is_empty());
        test.at(1, Going::Plays, 1);
        assert!(test.pass(9.0).is_empty());
        let effects = test.pass(1.0);
        test.is_out(&play, &effects, Some(Reason::Unreadable));
        assert!(test
            .session
            .tell(test.session.run, Command::Play, test.now)
            .is_empty());
    }

    #[test]
    fn what_plays_waits_eight_seconds_for_its_file() {
        let (mut test, play) = playing(false);
        for _ in 0..3 {
            test.say(Said::Waiting);
            assert!(test.pass(7.0).is_empty());
            test.say(Said::Working);
            assert!(test.pass(100.0).is_empty());
        }
        test.say(Said::Waiting);
        // To be told something meanwhile is not to have got anything.
        test.tell(&play, Command::Pause);
        assert!(test.pass(7.0).is_empty());
        test.at(3, Going::Paused, 1);
        let effects = test.pass(1.0);
        test.is_out(&play, &effects, Some(Reason::TimedOut));
        assert_eq!(test.partial().unwrap().shown, 3_000_000);
        // Nor has what it did before anything to do with what it is told then.
        let (mut test, play) = playing(false);
        test.tell(&play, Command::Seek(1));
        assert!(test.pass(9.0).is_empty());
        test.say(Said::Waiting);
        test.at(1, Going::Paused, 1);
        test.tell(&play, Command::Seek(2));
        test.say(Said::Working);
        assert!(test.pass(9.0).is_empty());
        let effects = test.pass(1.0);
        test.is_out(&play, &effects, Some(Reason::Unreadable));
    }

    #[test]
    fn what_plays_ends_with_its_file() {
        for look in [Look::Gone, Look::Changed] {
            let (mut test, play) = playing(false);
            let run = test.session.run;
            assert!(test.session.looked(run, Look::Same, test.now).is_empty());
            let effects = test.session.looked(run, look, test.now);
            test.is_out(&play, &effects, None);
            assert_eq!(test.session.view.gone, look == Look::Gone);
            // It is looked at still.
            test.session.looked(run, Look::Same, test.now);
            assert!(!test.session.view.gone);
        }
        let (mut test, play) = playing(true);
        let effects = test.pass(9.0);
        test.is_out(&play, &effects, None);
        assert!(test.session.view.gone);
        let (mut test, play) = playing(false);
        let why = Some(Reason::Disconnected);
        let effects = test.say(Said::End(End::Part { why, changed: true }));
        test.is_out(&play, &effects, why);
        assert!(test.session.view.changed);
        for how in 0..3 {
            let (mut test, play) = playing(false);
            let run = test.session.run;
            match how {
                0 => drop(test.choose("b")),
                1 => drop(test.session.close()),
                _ => {
                    let effects = test.session.broke(run, test.now);
                    test.is_out(&play, &effects, Some(Reason::Unreadable));
                }
            }
            assert!(play.is_over(), "{how}");
        }
        // It says that it did what nobody told it.
        let (mut test, play) = playing(false);
        let effects = test.at(1, Going::Paused, 1);
        test.is_out(&play, &effects, Some(Reason::Unreadable));
    }

    #[test]
    fn what_takes_too_much_to_play_is_too_large() {
        let (mut test, play) = playing(false);
        let run = test.session.run;
        assert!(test.session.uses(run, PLAYS, test.now).is_empty());
        let effects = test.session.uses(run, PLAYS + 1, test.now);
        assert!(play.is_over() && effects[..2] == [Effect::Stop, Effect::Unwatch]);
        let why = test.why();
        assert!(matches!(why, Some(Why::Failed(Reason::TooLarge { .. }))));
        assert!(test.session.due().is_none());
        // Some of it shows only when it is to begin.
        let (mut test, play) = playing(false);
        let why = crate::reason::Unplayable::Unknown;
        test.tell(&play, Command::Play);
        let effects = test.say(Said::End(End::Unplayable(why)));
        assert!(play.is_over() && effects[..2] == [Effect::Stop, Effect::Unwatch]);
        assert_eq!(test.why(), Some(Why::Unplayable(why)));
    }

    #[test]
    fn eight_seconds_without_data_are_too_long_and_seven_are_not() {
        let mut test = Test::found(true);
        for _ in 0..10 {
            test.say(Said::Waiting);
            assert_eq!(test.pass(7.0), []);
            test.say(Said::Working);
        }
        test.say(Said::Waiting);
        // Said again, with nothing got in between.
        test.pass(5.0);
        test.say(Said::Waiting);
        test.pass(2.9);
        assert_eq!(test.why(), None);
        let effects = test.pass(0.2);
        assert_eq!(test.why(), failed(Reason::TimedOut));
        assert!(effects.contains(&Effect::Stop));
        assert_eq!(
            test.session.view.action().map(|a| a.0),
            Some(Action::Reload)
        );
    }

    #[test]
    fn ten_seconds_of_work_are_too_long_and_waiting_is_none_of_it() {
        let mut test = Test::found(false);
        for _ in 0..3 {
            assert_eq!(test.pass(3.0), []);
            test.say(Said::Waiting);
            assert_eq!(test.pass(7.0), []);
            test.say(Said::Working);
        }
        assert_eq!(test.pass(0.9), []);
        let effects = test.pass(0.2);
        assert_eq!(test.why(), failed(Reason::Unreadable));
        assert!(effects.contains(&Effect::Stop));
        // What is still heard of it changes nothing.
        assert_eq!(test.part(), []);
        assert_eq!(test.pass(60.0), []);
    }

    #[test]
    fn what_is_there_stays_when_the_rest_fails() {
        for reason in [Reason::TimedOut, Reason::Disconnected, Reason::Unreadable] {
            let mut test = Test::found(false);
            test.part();
            match reason {
                Reason::TimedOut => {
                    test.say(Said::Waiting);
                    test.pass(8.0);
                }
                Reason::Unreadable => {
                    test.session.broke(test.session.run, test.now);
                }
                reason => {
                    let why = Some(reason);
                    let changed = false;
                    test.say(Said::End(End::Part { why, changed }));
                }
            }
            let partial = Partial {
                shown: 4,
                total: Some(9),
                unit: Unit::Bytes,
                why: Some(reason),
            };
            assert_eq!(test.partial(), Some(partial));
            assert_eq!(
                test.session.view.action().map(|a| a.0),
                Some(Action::Reload)
            );
        }
    }

    #[test]
    fn nothing_is_heard_of_a_file_that_is_not_the_last() {
        let mut test = Test::found(false);
        let old = test.session.run;
        test.choose(r"C:\a\c.png");
        let now = test.now;
        let part = Said::Part {
            shown: 1,
            total: None,
            unit: Unit::Things,
        };
        let end = Said::End(End::Failed(Reason::Damaged));
        assert_eq!(test.session.said(old, part, b"old", now), []);
        assert_eq!(test.session.said(old, end, b"", now), []);
        assert_eq!(test.session.broke(old, now), []);
        assert_eq!(test.session.looked(old, Look::Gone, now), []);
        assert_eq!(test.session.uses(old, u64::MAX / 2, now), []);
        let view = &test.session.view;
        assert_eq!(
            (view.name.as_str(), &view.state),
            ("c.png", &State::Loading)
        );
        assert!(!view.changed && !view.gone);
        test.session.close();
        assert_eq!(test.session.due(), None);
        assert_eq!(test.session.begin(None, now), [], "nothing is chosen");
    }

    #[test]
    fn a_download_takes_as_long_as_it_takes() {
        let mut test = Test::found(false);
        test.say(Said::End(End::Online));
        assert_eq!(test.why(), Some(Why::Online));
        test.session.begin(Some(Mark::default()), test.now);
        test.say(Said::Waiting);
        test.say(Said::Fetching);
        assert_eq!(test.session.view.state, State::Fetching);
        assert_eq!(test.pass(3_600.0), []);
        test.say(Said::Waiting);
        assert_eq!(test.session.view.state, State::Loading);
        assert!(!test.pass(8.0).is_empty(), "the clock runs again");
        // One that breaks meanwhile.
        test.session.begin(Some(Mark::default()), test.now);
        test.say(Said::Fetching);
        test.session.broke(test.session.run, test.now);
        assert_eq!(test.why(), failed(Reason::DownloadFailed));
        assert_eq!(test.session.view.action(), Some((Action::Fetch, "重试")));
    }

    #[test]
    fn memory_counts_with_what_came_of_it() {
        let mut test = Test::found(false);
        let run = test.session.run;
        assert_eq!(test.session.uses(run, 1_000, test.now), []);
        test.session.uses(run, 1_001, test.now);
        let limit = Limit::Memory(1_000);
        assert_eq!(test.why(), failed(Reason::TooLarge { size: 7, limit }));
        let mut test = Test::found(false);
        test.part();
        assert_eq!(test.session.uses(1, 996, test.now), []);
        test.session.uses(1, 997, test.now);
        assert!(test.partial().is_some());
    }

    #[test]
    fn a_shown_file_is_watched() {
        let mut test = Test::found(false);
        test.part();
        let effects = test.say(Said::End(End::Whole { changed: false }));
        assert!(matches!(effects.last(), Some(Effect::Watch { run: 1, .. })));
        let now = test.now;
        assert_eq!(test.session.looked(1, Look::Same, now), []);
        assert_eq!(test.session.looked(1, Look::Gone, now).len(), 1);
        assert!(test.session.view.gone);
        assert_eq!(test.session.looked(1, Look::Gone, now), []);
        // Back, and another one since.
        test.session.looked(1, Look::Changed, now);
        test.session.looked(1, Look::Same, now);
        assert!(test.session.view.changed && !test.session.view.gone);
        assert_eq!(test.pass(3_600.0), [], "a disk here answers in any case");
    }

    #[test]
    fn a_share_that_is_not_heard_of_is_gone_within_ten_seconds() {
        let mut test = Test::found(true);
        test.part();
        test.say(Said::End(End::Whole { changed: false }));
        assert_eq!(test.pass(8.0), []);
        test.session.looked(1, Look::Same, test.now);
        assert_eq!(test.pass(8.0), []);
        assert_eq!(test.pass(1.0).len(), 1);
        assert!(test.session.view.gone);
        assert_eq!(test.session.due(), None);
        assert_eq!(test.session.looked(1, Look::Same, test.now).len(), 1);
    }

    #[test]
    fn the_real_format_is_said_when_the_name_says_another() {
        for (format, actual) in [
            (Some(Format::Jpeg), None),
            (Some(Format::Png), Some(Format::Png)),
            (None, None),
        ] {
            let mut test = Test::found(false);
            test.say(Said::Format(format));
            test.say(Said::End(End::Unsupported));
            assert_eq!(test.session.view.actual, actual);
            assert_eq!(test.why(), Some(Why::Unsupported(format)));
        }
    }

    #[test]
    fn what_is_no_file_is_a_card_and_no_more() {
        let mut test = Test::new();
        let item = Selected::Item {
            name: "photo\u{202E}gpj.exe".into(),
            size: Some(5),
            modified: None,
        };
        let effects = test.session.select(1, item, test.now);
        // Only for what such files are called.
        let order = Order::Kind("exe".into());
        let started = |e: &Effect| match e {
            Effect::Start { path, order: o, .. } => path.is_empty() && *o == order,
            _ => false,
        };
        assert!(effects.iter().any(started));
        assert_eq!(test.why(), Some(Why::NoFile));
        assert_eq!(test.session.view.name, "photo[U+202E]gpj.exe");
        assert_eq!(test.card().size, Fact::Is(5));
        assert_eq!(test.card().modified, Fact::Unknown);
        test.say(Said::Kind(Some("应用程序".into())));
        test.say(Said::Done);
        assert_eq!(test.card().kind, Fact::Is("应用程序".into()));
        assert_eq!(test.session.due(), None);
        // A folder in a phone, say.
        let (name, size, modified) = ("DCIM".into(), None, None);
        let item = Selected::Item {
            name,
            size,
            modified,
        };
        let effects = test.session.select(2, item, test.now);
        assert!(!effects.iter().any(|e| matches!(e, Effect::Start { .. })));
        assert_eq!(test.card().about, About::Item);
    }

    #[test]
    fn a_folder_is_counted_for_sixty_seconds_and_a_decoders_ten_are_no_end_of_it() {
        let mut test = Test::folder();
        assert_eq!(test.card().modified, Fact::Is(5));
        assert!(test.count(59));
        assert_eq!(test.tree().1, Counting::Going);
        assert!(!test.count(2));
        let (count, counting) = test.tree();
        assert_eq!(counting, Counting::Stopped(Halt::Time));
        assert!(count.files > 290, "what was counted stays");
        assert_eq!(test.session.due(), None);
        // What is still heard of it changes nothing.
        assert_eq!(test.say(Said::Count(Count::default())), []);
        assert_eq!(test.tree().0, count);
    }

    #[test]
    fn a_disk_that_does_not_answer_for_eight_seconds_ends_a_count() {
        let mut test = Test::folder();
        test.count(12);
        let count = test.tree().0;
        assert_eq!(test.pass(7.7), []);
        // It answers, though there is nothing more to count: that is no news, and starts the eight seconds again.
        assert_eq!(test.say(Said::Count(count)), []);
        assert_eq!(test.pass(7.9), []);
        let effects = test.pass(0.2);
        assert!(matches!(effects[..], [Effect::Show(_), Effect::Stop]));
        assert_eq!(test.tree(), (count, Counting::Stopped(Halt::Silence)));
        // Its icon does not come from that disk.
        let mut test = Test::folder();
        test.count(12);
        test.pass(7.0);
        test.say(Said::Kind(Some("文件夹".into())));
        assert_eq!(test.card().kind, Fact::Is("文件夹".into()));
        test.pass(1.1);
        assert_eq!(test.tree().1, Counting::Stopped(Halt::Silence));
    }

    #[test]
    fn a_count_ends_as_the_worker_says() {
        let count = Count {
            files: 3,
            ..Count::default()
        };
        for (end, counting) in [
            (None, Counting::Whole),
            (Some(Halt::Items), Counting::Stopped(Halt::Items)),
        ] {
            let mut test = Test::folder();
            test.say(Said::Count(count));
            test.say(Said::Counted(Ok(end)));
            assert_eq!(test.tree(), (count, counting));
            // The rest of its sixty seconds is not waited for.
            test.pass(8.0);
            assert_eq!(test.session.due(), None);
            assert_eq!(test.tree(), (count, counting));
        }
        let mut test = Test::folder();
        test.say(Said::Counted(Err(Reason::NoPermission)));
        let closed = About::Folder(Tree::Closed(Reason::NoPermission));
        assert_eq!(test.card().about, closed);
        // The worker breaks.
        let mut test = Test::folder();
        test.say(Said::Count(count));
        let effects = test.session.broke(1, test.now);
        assert!(!effects.iter().any(|e| matches!(e, Effect::Log(_))));
        assert_eq!(test.tree(), (count, Counting::Stopped(Halt::Broken)));
        assert_eq!(test.card().kind, Fact::Unknown);
    }

    #[test]
    fn what_a_file_is_called_may_be_known_before_the_rest_and_after() {
        let mut test = Test::found(false);
        test.pass(6.0);
        assert_eq!(test.say(Said::Kind(Some("图片".into()))), []);
        test.say(Said::Waiting);
        test.pass(6.0);
        assert_eq!(test.say(Said::Icon(1)), []);
        // That is no word from the disk.
        test.pass(2.0);
        assert_eq!(test.why(), failed(Reason::TimedOut));
        assert_eq!(test.card().kind, Fact::Is("图片".into()));
        assert!(test.card().icon.is_some());

        let mut test = Test::found(false);
        test.say(Said::End(End::Failed(Reason::Damaged)));
        assert_eq!(test.card().kind, Fact::Coming);
        assert_eq!(test.card().size, Fact::Is(7));
        assert_eq!(test.say(Said::Kind(Some("图片".into()))).len(), 1);
        assert_eq!(test.say(Said::Icon(1)).len(), 1);
        assert_eq!(test.say(Said::Icon(1)), [], "the same again");
        // Too few dots for that.
        test.say(Said::Icon(2));
        assert_eq!(test.card().icon, None);
        assert_eq!(test.say(Said::Done), [Effect::Stop]);
        assert_eq!(test.why(), failed(Reason::Damaged));
    }

    #[test]
    fn a_drive_that_does_not_answer_is_said_to_and_the_others_stay() {
        let mut test = Test::new();
        let (place, name) = (Place::Computer, "此电脑".into());
        let effects = test
            .session
            .select(1, Selected::Place { place, name }, test.now);
        let order = Order::Computer;
        assert_eq!(effects.last(), Some(&ask(1, order)));
        let drive = |name: &str, space| Drive {
            name: name.into(),
            kind: crate::facts::DriveKind::Fixed,
            space,
        };
        let names = (String::new(), String::new());
        let space = crate::facts::Space::new(names, None, (9, 5), false);
        let drives = |d| vec![drive("C:", Fact::Is(space.clone())), drive("D:", d)];
        test.say(Said::Drives(drives(Fact::Coming)));
        test.pass(8.0);
        let about = About::Computer(drives(Fact::Unknown));
        assert_eq!(test.card().about, about);
        assert_eq!(test.session.due(), None);
    }

    #[test]
    fn of_folders_and_drives_no_part_of_the_name_is_written_down() {
        for end in [
            End::Failed(Reason::NoPermission),
            End::NoDrive {
                kind: crate::facts::DriveKind::Removable,
                why: Reason::Disconnected,
            },
        ] {
            let mut test = Test::new();
            let folder = Selected::Folder(r"C:\secret.plan".into());
            test.session.select(1, folder, test.now);
            let effects = test.say(Said::End(end));
            let Some(Effect::Log(problem)) = effects.last() else {
                panic!("{effects:?}")
            };
            assert_eq!((&problem.extension, problem.size), (&None, None));
        }
    }

    #[test]
    fn of_a_skipped_file_only_the_name_is_seen_and_what_was_there_is_gone() {
        let mut test = Test::found(false);
        let effects = test
            .session
            .select(2, Selected::Skipped("a.mp4".into()), test.now);
        assert!(!effects.iter().any(|e| matches!(e, Effect::Start { .. })));
        assert!(effects.contains(&Effect::Stop) && effects.contains(&Effect::Unwatch));
        assert_eq!(test.why(), Some(Why::Skipped));
        assert_eq!(test.session.view.name, "a.mp4");
        assert_eq!(test.session.view.action(), None);
    }

    #[test]
    fn only_failures_are_written_down() {
        let mut test = Test::found(false);
        let effects = test.say(Said::End(End::Failed(Reason::InUse)));
        let problem = Problem {
            extension: Some("jpg".into()),
            size: Some(7),
            reason: Reason::InUse,
        };
        assert_eq!(effects.last(), Some(&Effect::Log(problem)));
        let mut test = Test::found(false);
        let effects = test.say(Said::End(End::Unsupported));
        assert!(!effects.iter().any(|e| matches!(e, Effect::Log(_))));
    }
}
