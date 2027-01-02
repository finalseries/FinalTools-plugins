//! A game that is played. It has a thread of its own, which goes at the pace of the console, keeps the last minute to go back
//! to, and writes down what the game saves. The window only looks at what it painted last.

mod linked;

use std::collections::VecDeque;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, SendError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use lang::Text;
use mgba_core::{Game, RATE};

use crate::find;
use crate::hands::Held;
use crate::kept::Folder;
use crate::link::Link;
use crate::picture::{pack, unpack, Picture};
use crate::share::{Newer, One, Others, Who};
use crate::sound::{self, First, Tube};
use crate::win::{stay_awake, Alarm};
pub use linked::words;

/// How far one can go back, in seconds.
pub const BACK: usize = 60;
/// How many times as fast it goes with the key for it held.
pub const FAST: usize = 4;
/// Pictures between two moments that are kept, and between two times that it is written down where the game is.
const SECOND: u64 = 60;
const WRITES: u64 = 120 * SECOND;
/// How much sound there is to be in hand, in seconds. Less is a gap when the computer is busy, more is heard late.
const HAND: f64 = 0.06;
/// How much faster or slower the game goes to have as much. Nobody hears it.
const BEND: f64 = 0.01;
/// How often the last save is tried again, and how long after: whoever has the file does not have it for long.
const TRIES: usize = 4;
const AGAIN: Duration = Duration::from_millis(150);

const UNREAD: Text = Text::new("读不出这个存档", "Couldn’t read this save");
pub const UNREADABLE: Text = Text::new(
    "读不出这个游戏的存档。为了不弄丢它，先不开始",
    "Couldn’t read this game’s save. The game didn’t start, to keep the save safe",
);
const LOST: Text = Text::new(
    "读不出上次停下的地方。为了不弄丢它，先不开始。可以在「···」里选「从头开始」",
    "Couldn’t read where you left off. The game didn’t start, to keep your progress safe. To play from the beginning, choose Start Over in the “···” menu"
);
const NOT_GIVEN: Text = Text::new(
    "进度已经存好，但没能放一份给别的模拟器。下次打开会再试",
    "Your progress is saved, but it couldn’t be shared with other emulators. It’s tried again next time",
);

/// Where a game begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    /// As when the console is switched on.
    Start,
    /// Where it was left, if it was.
    Left,
    Spot(u32),
}

pub struct Order {
    pub path: PathBuf,
    pub id: String,
    pub from: From,
    pub folder: Folder,
    /// Who else may have saved something of it.
    pub others: Arc<Others>,
    /// The other person, for a game for two. Then it is switched on, wherever it was left.
    pub link: Option<Link>,
}

impl Order {
    /// For what it saved elsewhere.
    pub fn one(&self) -> One {
        One {
            path: self.path.clone(),
            id: self.id.clone(),
            folder: self.folder.clone(),
            others: self.others.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Loads,
    Goes,
    Stands,
    /// It did not begin, as somebody else went on with it: [`Now::newer`]. Nothing was done about that.
    Asks,
    /// It could not begin. [`Now::trouble`] says why.
    Fails,
}

/// What the window looks at.
#[derive(Clone, Default)]
pub struct Now {
    pub state: State,
    pub picture: Option<Arc<Picture>>,
    /// Another one for each picture.
    pub number: u64,
    /// While it stands: the pictures of the last minute, one for each second. The last is where it stands.
    pub past: Vec<Arc<Picture>>,
    pub fast: bool,
    /// The buttons that the game has as held.
    pub buttons: u16,
    /// For how long it was played, in seconds.
    pub seconds: u64,
    pub trouble: Option<Text>,
    pub newer: Option<Newer>,
    /// Whose save it began with, when that was newer than the one that was here.
    pub taken: Option<Who>,
    /// What is waited for of the other person, if that is to be said.
    pub waits: Option<Text>,
    /// The two do not play together any more, and why.
    pub apart: Option<Text>,
}

enum Tell {
    Stand,
    /// Goes on from this one of the past.
    Go(usize),
    /// Keeps this one of the past as a spot, and says whether it is on the disk.
    Spot(usize, u32, Done),
    End,
}

type Done = Box<dyn FnOnce(bool) + Send>;
type Shared = Arc<Mutex<Now>>;

fn lock(shared: &Shared) -> MutexGuard<'_, Now> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Dropped, it ends, and all of it is written down when that is done.
pub struct Play {
    tell: Sender<Tell>,
    shared: Shared,
    tube: Arc<Tube>,
    thread: Option<JoinHandle<()>>,
}

impl Play {
    /// `hands` says what is held, and None while the person is elsewhere: then the game stands.
    pub fn new(
        order: Order,
        volume: u8,
        hands: impl FnMut() -> Option<Held> + Send + 'static,
    ) -> Play {
        let (tell, tells) = channel();
        let (shared, tube) = (Shared::default(), Arc::new(Tube::default()));
        tube.loud(volume);
        let (now, pipe) = (shared.clone(), tube.clone());
        let thread = std::thread::spawn(move || {
            let (write, writes) = channel::<Job>();
            let told = now.clone();
            let writer = std::thread::spawn(move || {
                for job in writes {
                    if job().is_err() {
                        let words = Text::new(
                            "没能写下进度，磁盘可能满了或不能写入",
                            "Couldn’t save your progress. The disk may be full or read-only",
                        );
                        lock(&told).trouble = Some(words);
                    }
                }
            });
            let table = match looks_elsewhere(&order, &now) {
                Ok(true) => Table::new(order, &now, &pipe, write, hands),
                Ok(false) => {
                    drop(write);
                    let _ = writer.join();
                    return;
                }
                Err(words) => {
                    // Or the one that writes would wait for more.
                    drop(write);
                    Err(words)
                }
            };
            match table {
                Ok(table) => {
                    let sound = sound::begin(pipe.clone(), table.rate);
                    // As the thread that plays the sound: with less it has to wait on a busy computer, and there is a gap.
                    let _first = First::game();
                    table.run(&tells);
                    pipe.end();
                    let _ = sound.join();
                }
                Err(words) => {
                    let mut now = lock(&now);
                    (now.state, now.trouble) = (State::Fails, Some(words));
                }
            }
            let _ = writer.join();
        });
        Play {
            tell,
            shared,
            tube,
            thread: Some(thread),
        }
    }

    pub fn now(&self) -> Now {
        lock(&self.shared).clone()
    }

    /// Takes what went wrong, to be said once.
    pub fn trouble(&self) -> Option<Text> {
        let mut now = lock(&self.shared);
        match now.state {
            State::Fails => None,
            _ => now.trouble.take(),
        }
    }

    /// Whose save it began with, to be said once.
    pub fn taken(&self) -> Option<Who> {
        lock(&self.shared).taken.take()
    }

    pub fn loud(&self, volume: u8) {
        self.tube.loud(volume);
    }

    pub fn stand(&self) {
        let _ = self.tell.send(Tell::Stand);
    }

    pub fn go(&self, at: usize) {
        {
            // It does not stand any more, even before it goes.
            let mut now = lock(&self.shared);
            now.state = State::Loads;
            now.past.clear();
        }
        let _ = self.tell.send(Tell::Go(at));
    }

    /// `done` is told whether it is on the disk, on another thread.
    pub fn keep_spot(&self, at: usize, number: u32, done: impl FnOnce(bool) + Send + 'static) {
        let tell = Tell::Spot(at, number, Box::new(done));
        if let Err(SendError(Tell::Spot(_, _, done))) = self.tell.send(tell) {
            done(false);
        }
    }

    /// Ends it, and waits until all of it is written down. What could not be.
    pub fn end(mut self) -> Option<Text> {
        self.finish();
        self.trouble()
    }

    fn finish(&mut self) {
        let _ = self.tell.send(Tell::End);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Play {
    fn drop(&mut self) {
        self.finish();
    }
}

type Job = Box<dyn FnOnce() -> io::Result<()> + Send>;

/// What the game saves by itself, for the thread that writes. The one that plays asks whether it has to try again.
struct Saves {
    folder: Folder,
    id: String,
    /// The save from before this time was put aside.
    aside: AtomicBool,
    failed: AtomicBool,
}

impl Saves {
    fn write(&self, save: &[u8]) -> io::Result<()> {
        let done = self.put(save);
        self.failed.store(done.is_err(), Ordering::Relaxed);
        done
    }

    fn put(&self, save: &[u8]) -> io::Result<()> {
        if !self.aside.load(Ordering::Relaxed) {
            // Before that is done the old one is not written over.
            self.folder.copy_save(&self.id)?;
            self.aside.store(true, Ordering::Relaxed);
        }
        self.folder.put_save(&self.id, save)
    }

    /// The last one. Whether there is something to do is said by what is on the disk.
    fn last(&self, save: &[u8]) -> io::Result<()> {
        for _ in 1..TRIES {
            let there = self.folder.save(&self.id);
            if there.is_ok_and(|t| t == save) || self.write(save).is_ok() {
                return Ok(());
            }
            std::thread::sleep(AGAIN);
        }
        self.write(save)
    }
}

struct Moment {
    packed: Vec<u8>,
    picture: Arc<Picture>,
}

/// The game with all that belongs to it.
struct Table<'a, H> {
    seat: linked::Seat,
    one: One,
    /// Samples a second in the tube. The game's own are made into as many.
    rate: u32,
    hands: H,
    shared: &'a Shared,
    tube: &'a Tube,
    write: Sender<Job>,
    past: VecDeque<Moment>,
    saves: Arc<Saves>,
    /// What the game had saved when that was last given to be written.
    asked: Vec<u8>,
    /// Pictures since it began, as the person saw them.
    ticks: u64,
    /// What a picture's sound is taken into, and what is made of it for the tube.
    sound: Vec<[i16; 2]>,
    even: Vec<[i16; 2]>,
    /// The last that the game made.
    last: [i16; 2],
    alarm: Alarm,
}

enum Next {
    Stand,
    Go,
    End,
}

/// Before the game is switched on: whether it was saved elsewhere since. What is newer for certain is taken, and it goes on. Not
/// when it is to go on from where it was left here, which would be older then: that is for the window, as is what nobody can
/// know. False: it is to be asked.
fn looks_elsewhere(order: &Order, shared: &Shared) -> Result<bool, Text> {
    // The two showed each other what they have. And a spot is what the person wants, whatever was saved since.
    if order.link.is_some() || matches!(order.from, From::Spot(_)) {
        return Ok(true);
    }
    let one = order.one();
    let Some(newer) = one.newer().map_err(|_| UNREADABLE)? else {
        return Ok(true);
    };
    // One that cannot be read is there all the same.
    let was_left = || !matches!(order.folder.left(&order.id), Ok(None));
    if newer.sure && (order.from == From::Start || !was_left()) {
        one.take(&newer, &newer.theirs[0]).map_err(|_| UNREADABLE)?;
        lock(shared).taken = Some(newer.theirs[0].who);
        return Ok(true);
    }
    let mut now = lock(shared);
    (now.state, now.newer) = (State::Asks, Some(newer));
    Ok(false)
}

/// What the game saved until now, and [`Game::late`] with it.
pub fn saved(order: &Order) -> Result<(Vec<u8>, i64), Text> {
    let (game, saved) = open(order)?;
    Ok((saved, game.late()))
}

/// The game with what it saved.
fn open(order: &Order) -> Result<(Game, Vec<u8>), Text> {
    let Order {
        path, id, folder, ..
    } = order;
    let rom = find::read(path).ok().flatten();
    let rom = rom.ok_or(Text::new(
        "打不开这个游戏的文件，它可能被移走了",
        "Couldn’t open this game’s file. It may have been moved",
    ))?;
    if find::id(&rom) != *id {
        return Err(Text::new(
            "这个文件已经换成了别的游戏，所以没有开始",
            "This file is a different game now, so it didn’t start",
        ));
    }
    let saved = folder.save(id).map_err(|_| UNREADABLE)?;
    let game = Game::open(rom, &saved).ok_or(Text::new(
        "这个文件不是能玩的游戏",
        "This file isn’t a game that can be played",
    ))?;
    Ok((game, saved))
}

/// Whether the game of this order can go to a moment. An error says why it cannot even be opened.
pub fn fits(order: &Order, moment: &[u8]) -> Result<bool, Text> {
    let mut game = open(order)?.0;
    Ok(game.go_to(moment, false))
}

impl<'a, H: FnMut() -> Option<Held>> Table<'a, H> {
    fn new(
        mut order: Order,
        shared: &'a Shared,
        tube: &'a Tube,
        write: Sender<Job>,
        hands: H,
    ) -> Result<Self, Text> {
        let (mut game, saved) = open(&order)?;
        let link = order.link.take();
        if link
            .as_ref()
            .is_some_and(|l| !l.brought(&saved, game.late()))
        {
            return Err(linked::CHANGED);
        }
        let Order {
            id, from, folder, ..
        } = &order;
        let from = if link.is_some() { &From::Start } else { from };
        let moment = match from {
            From::Start => None,
            From::Left => folder.left(id).map_err(|_| LOST)?,
            From::Spot(n) => Some(folder.spot(id, *n).ok_or(UNREAD)?),
        };
        if let Some(moment) = moment {
            // What the game saved since is newer than what it had there.
            if !game.go_to(&moment, false) {
                return Err(match from {
                    From::Spot(_) => UNREAD,
                    // It would be written over soon.
                    _ => LOST,
                });
            }
        }
        // Where most games for the GBA go from the half of it, as soon as they begin.
        let rate = game.sound_rate().max(65_536);
        let seat = match link {
            Some(link) => linked::Seat::Linked(Box::new(linked::Linked::new(game, link)?)),
            None => linked::Seat::Alone(game),
        };
        Ok(Table {
            rate,
            seat,
            one: order.one(),
            saves: Arc::new(Saves {
                folder: folder.clone(),
                id: id.clone(),
                aside: AtomicBool::new(false),
                failed: AtomicBool::new(false),
            }),
            asked: saved,
            hands,
            shared,
            tube,
            write,
            past: VecDeque::new(),
            ticks: 0,
            sound: Vec::new(),
            even: Vec::new(),
            last: [0; 2],
            alarm: Alarm::new(),
        })
    }

    fn run(mut self, tells: &Receiver<Tell>) {
        let mut next = Next::Go;
        loop {
            let linked = self.seat.is_linked();
            next = match next {
                Next::Go if linked => self.goes_linked(tells),
                Next::Stand if linked => self.stands_linked(tells),
                Next::Go => self.goes(tells),
                Next::Stand => self.stands(tells),
                Next::End => break,
            };
        }
        let (saves, last) = (self.saves, self.seat.end());
        let (one, shared) = (self.one, self.shared.clone());
        if !last.is_empty() {
            let _ = self.write.send(Box::new(move || {
                saves.last(&last)?;
                if one.give().is_err() {
                    lock(&shared).trouble.get_or_insert(NOT_GIVEN);
                }
                Ok(())
            }));
        }
    }

    /// Until it is to stand or to end. Where it is then is written down.
    fn goes(&mut self, tells: &Receiver<Tell>) -> Next {
        let mut stale = self.begins();
        let mut due = Instant::now();
        let next = loop {
            match tells.try_recv() {
                Ok(Tell::Stand) => break Next::Stand,
                Ok(Tell::End) | Err(TryRecvError::Disconnected) => break Next::End,
                Ok(Tell::Spot(_, _, done)) => done(false),
                Ok(Tell::Go(_)) | Err(TryRecvError::Empty) => {}
            }
            let Some(held) = (self.hands)() else {
                break Next::Stand;
            };
            let Some(held) = fresh(&mut stale, held) else {
                break Next::Stand;
            };
            let long = self.tick(held.buttons, held.fast);
            due += long.mul_f64(1. + self.bend());
            // After the computer slept, or was too busy: not all of it at once.
            due = due.max(Instant::now() - Duration::from_millis(50));
            self.alarm.wait(due);
        };
        self.rests();
        next
    }

    /// The sound and the computer are made ready for it to go. What is held then was pressed for something else.
    fn begins(&mut self) -> Held {
        let mut stale = (self.hands)().unwrap_or_default();
        stale.pause = true;
        let hand = self.rate as f64 * HAND;
        // As much of nothing, or it would take seconds until there is enough.
        let nothing = (hand - self.tube.left().unwrap_or(0) as f64).max(0.) as usize;
        self.tube
            .put(std::iter::repeat_n([0; 2], nothing), self.rate as usize);
        self.tube.turn(true);
        stay_awake(true);
        stale
    }

    /// How much longer the next picture is to be seen, for there to be as much sound in hand as there should.
    fn bend(&self) -> f64 {
        let hand = self.rate as f64 * HAND;
        let left = self.tube.left().map_or(hand, |l| l as f64);
        ((left - hand) / hand).clamp(-1., 1.) * BEND
    }

    /// It stands now. All of it is written down.
    fn rests(&mut self) {
        stay_awake(false);
        self.tube.turn(false);
        self.remember();
        self.write_save();
        self.write_left();
        let mut now = lock(self.shared);
        now.state = State::Stands;
        now.fast = false;
        now.buttons = 0;
        now.waits = None;
        now.past = self.past.iter().map(|m| m.picture.clone()).collect();
    }

    /// One picture for the person, and how long it is to be seen: as long as its sound. A GB makes a longer one when it
    /// switches its screen on.
    fn tick(&mut self, buttons: u16, fast: bool) -> Duration {
        let times = if fast { FAST } else { 1 };
        for _ in 0..times {
            self.seat.alone().frame(buttons);
            self.hear(times as u32);
        }
        self.show(buttons, fast)
    }

    /// Takes the sound of the picture that was just made, which goes by `times` as fast.
    fn hear(&mut self, times: u32) {
        let game = self.seat.own();
        game.take_sound(&mut self.sound);
        // Asked each time: a game for the GBA sets it, and may do so again.
        let rate = game.sound_rate() * times;
        let (even, last) = (&mut self.even, &mut self.last);
        sound::convert(&self.sound, rate, even, self.rate, last);
        self.sound.clear();
    }

    /// The person sees and hears it, and it is kept what is to be kept. How long it is to be seen.
    fn show(&mut self, buttons: u16, fast: bool) -> Duration {
        let long = self.even.len() as f64 / f64::from(self.rate);
        self.tube.put(self.even.drain(..), self.rate as usize / 4);
        self.ticks += 1;
        let picture = Arc::new(Picture::of(self.seat.own()));
        {
            let mut now = lock(self.shared);
            now.state = State::Goes;
            now.picture = Some(picture);
            now.number += 1;
            now.fast = fast;
            now.buttons = buttons;
            now.seconds = self.ticks / SECOND;
            now.waits = None;
        }
        // Not all with the same picture.
        match self.ticks % SECOND {
            0 if !self.seat.is_linked() => self.remember(),
            20 => self.write_save(),
            40 if self.ticks % WRITES == 40 => self.write_left(),
            _ => {}
        }
        // Never none at all, or it would not rest.
        Duration::from_secs_f64(long.max(0.5 / RATE))
    }

    fn remember(&mut self) {
        // Nobody goes back in a game for two: there only the picture is looked at.
        let packed = match self.seat.is_linked() {
            true => Some(Vec::new()),
            false => self.seat.own().moment().map(|m| pack(&m)),
        };
        let Some(packed) = packed else { return };
        if self.past.len() > BACK {
            self.past.pop_front();
        }
        self.past.push_back(Moment {
            packed,
            picture: Arc::new(Picture::of(self.seat.own())),
        });
    }

    fn write_save(&mut self) {
        let saved = self.seat.own().saved();
        let failed = self.saves.failed.swap(false, Ordering::Relaxed);
        if saved.is_empty() || saved == self.asked && !failed {
            return;
        }
        self.asked.clone_from(&saved);
        let saves = self.saves.clone();
        let _ = self.write.send(Box::new(move || saves.write(&saved)));
    }

    fn write_left(&mut self) {
        let Some(moment) = self.seat.own().moment() else {
            return;
        };
        let picture = Picture::of(self.seat.own());
        let (id, folder) = (self.one.id.clone(), self.one.folder.clone());
        let _ = self
            .write
            .send(Box::new(move || folder.put_left(&id, &moment, &picture)));
    }

    fn stands(&mut self, tells: &Receiver<Tell>) -> Next {
        loop {
            match tells.recv() {
                Err(_) | Ok(Tell::End) => return Next::End,
                Ok(Tell::Stand) => {}
                Ok(Tell::Go(at)) => {
                    self.go_back(at);
                    return Next::Go;
                }
                Ok(Tell::Spot(at, number, done)) => {
                    let Some(moment) = self.past.get(at) else {
                        done(false);
                        continue;
                    };
                    let (packed, picture) = (moment.packed.clone(), moment.picture.clone());
                    let (id, folder) = (self.one.id.clone(), self.one.folder.clone());
                    // Whoever wanted it is told, and says so.
                    let _ = self.write.send(Box::new(move || {
                        let moment = unpack(&packed);
                        let kept = moment.map(|m| folder.put_spot(&id, number, &m, &picture));
                        done(kept.is_some_and(|k| k.is_ok()));
                        Ok(())
                    }));
                }
            }
        }
    }

    /// What came after is gone, also what the game saved in it. The save from before all of it is still aside.
    fn go_back(&mut self, at: usize) {
        if at + 1 < self.past.len() {
            let moment = unpack(&self.past[at].packed);
            if moment.is_some_and(|m| self.seat.alone().go_to(&m, true)) {
                self.past.truncate(at + 1);
            } else {
                lock(self.shared).trouble = Some(Text::new(
                    "没能回到那里，从停下的地方继续",
                    "Couldn’t go back to that point. Continuing from where you paused",
                ));
            }
        }
        // It is put there again as soon as the game stands.
        self.past.pop_back();
    }
}

/// What is held without what was held before it began. None when it is to stand.
fn fresh(stale: &mut Held, held: Held) -> Option<Held> {
    stale.buttons &= held.buttons;
    stale.fast &= held.fast;
    stale.pause &= held.pause;
    (!held.pause || stale.pause).then_some(Held {
        buttons: held.buttons & !stale.buttons,
        fast: held.fast && !stale.fast,
        pause: false,
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::kept::tests::Temporary;
    use crate::kept::Face;
    use crate::tiny;
    use mgba_core::button;
    use std::path::Path;

    pub struct Test {
        pub own: Temporary,
        pub held: Arc<Mutex<Option<Held>>>,
    }

    impl Test {
        pub fn new() -> Test {
            let own = Temporary::new();
            std::fs::write(own.0.join("Game.gba"), tiny::gba()).unwrap();
            Test {
                own,
                held: Arc::new(Mutex::new(Some(Held::default()))),
            }
        }

        pub fn folder(&self) -> Folder {
            Folder::new(&self.own.0.join("own"))
        }

        pub fn id(&self) -> String {
            find::id(&tiny::gba())
        }

        pub fn play(&self, from: From) -> Play {
            let held = self.held.clone();
            let order = Order {
                path: self.own.0.join("Game.gba"),
                id: self.id(),
                from,
                folder: self.folder(),
                others: Default::default(),
                link: None,
            };
            Play::new(order, 0, move || *held.lock().unwrap())
        }

        fn hold(&self, held: Option<Held>) {
            *self.held.lock().unwrap() = held;
        }
    }

    pub fn until(play: &Play, what: impl Fn(&Now) -> bool) -> Now {
        let began = Instant::now();
        loop {
            let now = play.now();
            if what(&now) {
                return now;
            }
            assert!(began.elapsed() < Duration::from_secs(20), "{:?}", now.state);
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    fn point(now: &Now, at: usize) -> u32 {
        now.picture.as_ref().unwrap().points[at]
    }

    #[test]
    fn it_goes_at_the_pace_of_the_console() {
        let test = Test::new();
        let play = test.play(From::Left);
        let first = until(&play, |n| n.number > 30).number;
        let began = Instant::now();
        let last = until(&play, |n| n.number >= first + 90).number;
        let rate = (last - first) as f64 / began.elapsed().as_secs_f64();
        // The busy computers of the tests are given some room.
        assert!((50.0..64.).contains(&rate), "{rate}");
    }

    #[test]
    fn its_sound_is_as_long_as_its_pictures() {
        let test = Test::new();
        let order = Order {
            path: test.own.0.join("Game.gba"),
            id: test.id(),
            from: From::Start,
            folder: test.folder(),
            others: Default::default(),
            link: None,
        };
        let (shared, tube) = (Shared::default(), Tube::default());
        let (write, _writes) = channel();
        let mut table = Table::new(order, &shared, &tube, write, || None).unwrap();
        let first = table.seat.own().sound_rate();
        for fast in [false, true] {
            let long: Duration = (0..60).map(|_| table.tick(0, fast)).sum();
            assert!((long.as_secs_f64() * RATE - 60.).abs() < 1.5, "{long:?}");
        }
        // The game made another rate of it meanwhile, as those that are sold do.
        assert_ne!(table.seat.own().sound_rate(), first);
    }

    #[test]
    fn it_stands_goes_back_and_goes_on() {
        let test = Test::new();
        let play = test.play(From::Left);
        until(&play, |n| n.seconds >= 2);
        play.stand();
        let stands = until(&play, |n| n.state == State::Stands);
        assert_eq!(stands.past.len(), 3);
        assert_eq!(stands.past[2].points, stands.picture.unwrap().points);
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(play.now().number, stands.number);

        let (tell, told) = channel();
        play.keep_spot(0, 1, move |kept| tell.send(kept).unwrap());
        assert_eq!(told.recv(), Ok(true));
        let (tell, told) = channel();
        play.keep_spot(9, 2, move |kept| tell.send(kept).unwrap());
        assert_eq!(told.recv(), Ok(false));
        play.go(0);
        until(&play, |n| n.state == State::Goes);
        play.stand();
        let stands = until(&play, |n| n.state == State::Stands);
        assert_eq!(stands.past.len(), 1);
        drop(play);
        let folder = test.folder();
        assert_eq!(folder.save(&test.id()).unwrap()[0], 0);
        assert!(folder.left(&test.id()).unwrap().is_some());
        assert!(folder.spot(&test.id(), 1).is_some());
        assert!(folder.face(&test.id(), Face::Spot(1)).is_some());
        assert_eq!(play_once(&test, From::Spot(1)).trouble, None);
        assert_eq!(play_once(&test, From::Spot(2)).state, State::Fails);
    }

    fn play_once(test: &Test, from: From) -> Now {
        let play = test.play(from);
        until(&play, |n| n.number > 5 || n.state == State::Fails)
    }

    #[test]
    fn the_save_is_there_the_next_time() {
        let test = Test::new();
        for count in 0..3 {
            play_once(&test, From::Start);
            assert_eq!(test.folder().save(&test.id()).unwrap()[0], count);
        }
        // Where it was left it was switched on long ago: nothing is counted.
        play_once(&test, From::Left);
        assert_eq!(test.folder().save(&test.id()).unwrap()[0], 2);
    }

    #[test]
    fn a_save_of_another_emulator_is_taken_once() {
        let test = Test::new();
        std::fs::write(test.own.0.join("Game.sav"), vec![40; 0x8000]).unwrap();
        for count in [41, 42] {
            play_once(&test, From::Start);
            assert_eq!(test.folder().save(&test.id()).unwrap()[0], count);
        }
        let other = std::fs::read(test.own.0.join("Game.sav")).unwrap();
        assert_eq!(other[0], 40);
    }

    #[test]
    fn a_game_that_was_left_asks_before_it_goes_on_elsewhere() {
        let test = Test::new();
        play_once(&test, From::Start);
        // What is played ends with the same in the folder that the person can open.
        let open = test.folder().saves().join("Game.sav");
        assert_eq!(std::fs::read(&open).unwrap()[0], 0);
        std::fs::write(&open, vec![40; 0x8000]).unwrap();
        let play = test.play(From::Left);
        let now = until(&play, |n| n.state != State::Loads);
        assert_eq!(now.state, State::Asks);
        assert!(now.newer.unwrap().sure);
        assert_eq!(play.end(), None);
        assert_eq!(test.folder().save(&test.id()).unwrap()[0], 0);
        // A spot is gone to whatever there is, and from the beginning there is nothing to lose.
        assert_eq!(play_once(&test, From::Spot(7)).state, State::Fails);
        let now = play_once(&test, From::Start);
        assert_eq!((now.state, now.taken), (State::Goes, Some(Who::Folder)));
        assert_eq!(test.folder().save(&test.id()).unwrap()[0], 41);
    }

    /// With a RetroArch of its own, whose `cores` has mGBA's: its file with the settings is written here.
    #[test]
    #[ignore = "starts the RetroArch in FT_RETROARCH"]
    fn retroarch_goes_on_with_it_and_back() {
        let program = std::env::var_os("FT_RETROARCH").expect("FT_RETROARCH is a program");
        let test = Test::new();
        let others = crate::share::tests::retroarch(Path::new(&program));
        let play = || {
            let order = Order {
                path: test.own.0.join("Game.gba"),
                id: test.id(),
                from: From::Start,
                folder: test.folder(),
                others: others.clone(),
                link: None,
            };
            let play = Play::new(order, 0, || Some(Held::default()));
            let now = until(&play, |n| n.number > 5 || n.state == State::Fails);
            assert_eq!(play.end(), None);
            now.taken
        };
        // Nothing is seen or heard of it, and it keeps nothing of this.
        let quiet = test.own.0.join("quiet.cfg");
        let words = ["video", "audio", "input", "joypad"];
        let words = words.map(|w| match w {
            "joypad" => "input_joypad_driver = \"null\"\n".into(),
            w => format!("{w}_driver = \"null\"\n"),
        });
        let words = words.concat() + "config_save_on_exit = \"false\"\n";
        std::fs::write(&quiet, words).unwrap();
        let own = Path::new(&program).parent().unwrap();
        let there = own.join("saves/mGBA/Game.srm");
        let _ = std::fs::remove_file(&there);
        let mut count = 0;
        for _ in 0..2 {
            play();
            assert_eq!(test.folder().save(&test.id()).unwrap()[0], count);
            assert_eq!(std::fs::read(&there).unwrap()[0], count);
            // What was written by both within a moment is told apart all the same, as it is another.
            let done = std::process::Command::new(&program)
                .arg("-L")
                .arg(own.join("cores/mgba_libretro.dll"))
                .arg(format!("--appendconfig={}", quiet.display()))
                .arg("--max-frames=120")
                .arg(test.own.0.join("Game.gba"))
                .current_dir(own)
                .status()
                .unwrap();
            assert!(done.success(), "{done:?}");
            let theirs = std::fs::read(&there).unwrap();
            println!("{} bytes, {}", theirs.len(), theirs[0]);
            // It was switched on there once more, with ours in it.
            assert_eq!(theirs[0], count + 1);
            count += 2;
        }
        assert_eq!(play(), Some(Who::RetroArch));
        let _ = std::fs::remove_file(&there);
    }

    /// Has a file as another program does that lets nobody else at it.
    fn grab(path: &Path) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        let mut how = std::fs::OpenOptions::new();
        how.read(true).share_mode(0).open(path).unwrap()
    }

    #[test]
    fn another_emulators_save_that_does_not_change_is_kept_too() {
        let test = Test::new();
        std::fs::write(test.own.0.join("Game.gba"), tiny::gb(1)).unwrap();
        let id = find::id(&tiny::gb(1));
        let play = || {
            let order = Order {
                path: test.own.0.join("Game.gba"),
                id: id.clone(),
                from: From::Start,
                folder: test.folder(),
                others: Default::default(),
                link: None,
            };
            let play = Play::new(order, 0, || Some(Held::default()));
            let now = until(&play, |n| n.number > 5 || n.state == State::Fails);
            assert_eq!(play.end(), None);
            now
        };
        std::fs::write(test.own.0.join("Game.sav"), vec![40; 0x2000]).unwrap();
        let held = grab(&test.own.0.join("Game.sav"));
        assert!(play().trouble.unwrap().contains("存档"));
        assert!(test.folder().save(&id).unwrap().is_empty());
        drop(held);
        assert_eq!(play().trouble, None);
        std::fs::remove_file(test.own.0.join("Game.sav")).unwrap();
        assert_eq!(test.folder().save(&id).unwrap()[0], 40);
    }

    #[test]
    fn a_save_that_could_not_be_written_is_tried_again() {
        let test = Test::new();
        play_once(&test, From::Start);
        let own = test.own.0.join("own/games").join(test.id());
        // It can be read, and nothing takes its place.
        let held = {
            use std::os::windows::fs::OpenOptionsExt;
            let mut how = std::fs::OpenOptions::new();
            how.read(true).share_mode(1).open(own.join("game.sav"))
        };
        let play = test.play(From::Start);
        until(&play, |n| n.trouble.is_some());
        assert!(play.trouble().unwrap().contains("进度"));
        assert_eq!(test.folder().save(&test.id()).unwrap()[0], 0);
        drop(held);
        // The game saved nothing since. It is written all the same.
        let began = Instant::now();
        while test.folder().save(&test.id()).unwrap()[0] != 1 {
            assert!(began.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(10));
        }
        play.trouble();
        assert_eq!(play.end(), None);
        assert_eq!(std::fs::read(own.join("game-before.sav")).unwrap()[0], 0);
    }

    #[test]
    fn a_save_is_not_written_over_before_it_is_aside() {
        let test = Test::new();
        play_once(&test, From::Start);
        let own = test.own.0.join("own/games").join(test.id());
        std::fs::write(own.join("game-before.sav"), b"older").unwrap();
        let held = grab(&own.join("game-before.sav"));
        let play = test.play(From::Start);
        until(&play, |n| n.seconds >= 1);
        assert!(play.end().unwrap().contains("进度"));
        assert_eq!(test.folder().save(&test.id()).unwrap()[0], 0);
        drop(held);
    }

    #[test]
    fn where_it_was_left_is_not_lost_when_it_cannot_be_read() {
        let test = Test::new();
        play_once(&test, From::Left);
        let left = test
            .own
            .0
            .join("own/games")
            .join(test.id())
            .join("left.moment");
        let held = grab(&left);
        assert_eq!(play_once(&test, From::Left).state, State::Fails);
        drop(held);
        let was = std::fs::read(&left).unwrap();
        assert_eq!(play_once(&test, From::Left).trouble, None);
        // A moment of nothing that this game was at.
        for broken in [pack(b"no moment"), was[..was.len() / 2].to_vec()] {
            std::fs::write(&left, &broken).unwrap();
            let now = play_once(&test, From::Left);
            assert!(now.trouble.unwrap().contains("从头开始"));
            assert_eq!(std::fs::read(&left).unwrap(), broken);
        }
    }

    #[test]
    fn what_was_held_before_is_not_for_the_game() {
        let test = Test::new();
        let a = Held {
            buttons: button::A,
            ..Held::default()
        };
        test.hold(Some(a));
        let play = test.play(From::Left);
        let up = point(&until(&play, |n| n.number > 20), 1);
        test.hold(Some(Held::default()));
        let number = play.now().number;
        until(&play, |n| n.number > number + 4);
        assert_eq!(play.now().buttons, 0);
        test.hold(Some(a));
        until(&play, |n| point(n, 1) != up);
        assert_eq!(play.now().buttons, button::A);
        // The person went elsewhere.
        test.hold(None);
        assert_eq!(until(&play, |n| n.state == State::Stands).buttons, 0);
        // The trigger that made it stand does not do it again until it is let go.
        let pause = Held {
            pause: true,
            ..Held::default()
        };
        test.hold(Some(pause));
        play.go(play.now().past.len() - 1);
        let number = until(&play, |n| n.state == State::Goes).number;
        until(&play, |n| n.number > number + 10);
        test.hold(Some(Held::default()));
        let number = play.now().number;
        until(&play, |n| n.number > number + 4);
        test.hold(Some(pause));
        until(&play, |n| n.state == State::Stands);
    }

    #[test]
    fn it_says_why_it_does_not_begin() {
        let test = Test::new();
        std::fs::create_dir_all(
            test.own
                .0
                .join("own/games")
                .join(test.id())
                .join("game.sav"),
        )
        .unwrap();
        let now = play_once(&test, From::Left);
        assert!(now.trouble.unwrap().contains("存档"));
        std::fs::write(test.own.0.join("Game.gba"), tiny::gb(1)).unwrap();
        let now = play_once(&test, From::Left);
        assert!(now.trouble.unwrap().contains("别的游戏"));
        std::fs::remove_file(test.own.0.join("Game.gba")).unwrap();
        let now = play_once(&test, From::Left);
        assert!(now.trouble.unwrap().contains("移走"));
    }
}
