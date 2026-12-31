//! A game that is played. It has a thread of its own, which goes at the pace of the console, keeps the last minute to go back
//! to, and writes down what the game saves. The window only looks at what it painted last.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mgba_core::{Game, RATE};

use crate::find;
use crate::hands::Held;
use crate::kept::Folder;
use crate::picture::{pack, unpack, Picture};
use crate::sound::{self, Tube};
use crate::win::{stay_awake, Alarm};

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
/// The largest save that other emulators write: 128 KB, and a clock.
const SAVE: u64 = 132 << 10;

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
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Loads,
    Goes,
    Stands,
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
    /// For how long it was played, in seconds.
    pub seconds: u64,
    pub trouble: Option<String>,
}

enum Tell {
    Stand,
    /// Goes on from this one of the past.
    Go(usize),
    /// Keeps this one of the past as a spot.
    Spot(usize, u32),
    End,
}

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
                        let words = "没能写下进度，磁盘可能满了或不能写入";
                        lock(&told).trouble = Some(words.into());
                    }
                }
            });
            match Table::new(&order, &now, &pipe, write, hands) {
                Ok(table) => {
                    let sound = sound::begin(pipe.clone(), table.rate);
                    table.run(&tells);
                    pipe.end();
                    let _ = sound.join();
                }
                Err(words) => {
                    let mut now = lock(&now);
                    (now.state, now.trouble) = (State::Fails, Some(words.into()));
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
    pub fn trouble(&self) -> Option<String> {
        let mut now = lock(&self.shared);
        match now.state {
            State::Fails => None,
            _ => now.trouble.take(),
        }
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

    pub fn keep_spot(&self, at: usize, number: u32) {
        let _ = self.tell.send(Tell::Spot(at, number));
    }
}

impl Drop for Play {
    fn drop(&mut self) {
        let _ = self.tell.send(Tell::End);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

type Job = Box<dyn FnOnce() -> std::io::Result<()> + Send>;

struct Moment {
    packed: Vec<u8>,
    picture: Arc<Picture>,
}

/// The game with all that belongs to it.
struct Table<'a, H> {
    game: Game,
    id: String,
    folder: Folder,
    rate: u32,
    hands: H,
    shared: &'a Shared,
    tube: &'a Tube,
    write: Sender<Job>,
    past: VecDeque<Moment>,
    /// What the game had saved when that was written last.
    saved: Vec<u8>,
    /// The save from before this time was put aside.
    aside: bool,
    /// Pictures since it began, as the person saw them.
    ticks: u64,
    sound: Vec<[i16; 2]>,
    alarm: Alarm,
}

enum Next {
    Stand,
    Go,
    End,
}

/// What another emulator saved beside the game's file, for one that was never played here.
fn beside(path: &Path) -> Option<Vec<u8>> {
    let path = path.with_extension("sav");
    let size = std::fs::metadata(&path).ok()?.len();
    let fits = (1..=SAVE).contains(&size);
    fits.then(|| std::fs::read(path).ok())?
}

impl<'a, H: FnMut() -> Option<Held>> Table<'a, H> {
    fn new(
        order: &Order,
        shared: &'a Shared,
        tube: &'a Tube,
        write: Sender<Job>,
        hands: H,
    ) -> Result<Self, &'static str> {
        let Order {
            path,
            id,
            from,
            folder,
        } = order;
        let rom = find::read(path).ok_or("打不开这个游戏的文件，它可能被移走了")?;
        if find::id(&rom) != *id {
            return Err("这个文件已经换成了别的游戏，请重新打开面板");
        }
        let unreadable = "读不出这个游戏的存档。为了不弄丢它，先不开始";
        let kept = folder.save(id).map_err(|_| unreadable)?;
        let saved = match kept.is_empty() {
            true => beside(path).unwrap_or_default(),
            false => kept,
        };
        let mut game = Game::open(rom, &saved).ok_or("这个文件不是能玩的游戏")?;
        let moment = match from {
            From::Start => None,
            From::Left => folder.left(id),
            From::Spot(n) => Some(folder.spot(id, *n).ok_or("读不出这个存档")?),
        };
        if let Some(moment) = moment {
            // What the game saved since is newer than what it had there.
            let gone = game.go_to(&moment, false);
            if !gone && matches!(from, From::Spot(_)) {
                return Err("读不出这个存档");
            }
        }
        Ok(Table {
            rate: game.sound_rate(),
            game,
            id: id.clone(),
            folder: folder.clone(),
            hands,
            shared,
            tube,
            write,
            past: VecDeque::new(),
            saved,
            aside: false,
            ticks: 0,
            sound: Vec::new(),
            alarm: Alarm::new(),
        })
    }

    fn run(mut self, tells: &Receiver<Tell>) {
        let mut next = Next::Go;
        loop {
            next = match next {
                Next::Go => self.goes(tells),
                Next::Stand => self.stands(tells),
                Next::End => break,
            };
        }
        let (id, folder) = (self.id.clone(), self.folder.clone());
        let (before, last) = (self.saved, self.game.end());
        if !last.is_empty() && last != before {
            let _ = self
                .write
                .send(Box::new(move || folder.put_save(&id, &last)));
        }
    }

    /// Until it is to stand or to end. Where it is then is written down.
    fn goes(&mut self, tells: &Receiver<Tell>) -> Next {
        // What is held as it begins was pressed for something else.
        let mut stale = (self.hands)().unwrap_or_default();
        stale.pause = true;
        let hand = self.rate as f64 * HAND;
        // As much of nothing, or it would take seconds until there is enough.
        let nothing = (hand - self.tube.left().unwrap_or(0) as f64).max(0.) as usize;
        self.tube
            .put(std::iter::repeat_n([0; 2], nothing), self.rate as usize);
        self.tube.turn(true);
        stay_awake(true);
        let mut due = Instant::now();
        let next = loop {
            match tells.try_recv() {
                Ok(Tell::Stand) => break Next::Stand,
                Ok(Tell::End) | Err(TryRecvError::Disconnected) => break Next::End,
                Ok(Tell::Go(_) | Tell::Spot(..)) | Err(TryRecvError::Empty) => {}
            }
            let Some(held) = (self.hands)() else {
                break Next::Stand;
            };
            stale.buttons &= held.buttons;
            stale.fast &= held.fast;
            stale.pause &= held.pause;
            if held.pause && !stale.pause {
                break Next::Stand;
            }
            self.tick(held.buttons & !stale.buttons, held.fast && !stale.fast);
            let left = self.tube.left().map_or(hand, |l| l as f64);
            let bend = ((left - hand) / hand).clamp(-1., 1.) * BEND;
            due += Duration::from_secs_f64((1. + bend) / RATE);
            // After the computer slept, or was too busy: not all of it at once.
            due = due.max(Instant::now() - Duration::from_millis(50));
            self.alarm.wait(due);
        };
        stay_awake(false);
        self.tube.turn(false);
        self.remember();
        self.write_save();
        self.write_left();
        let mut now = lock(self.shared);
        now.state = State::Stands;
        now.fast = false;
        now.past = self.past.iter().map(|m| m.picture.clone()).collect();
        next
    }

    /// One picture for the person.
    fn tick(&mut self, buttons: u16, fast: bool) {
        for _ in 0..if fast { FAST } else { 1 } {
            self.game.frame(buttons);
            self.game.take_sound(&mut self.sound);
        }
        let every = if fast { FAST } else { 1 };
        let sound = self.sound.iter().step_by(every).copied();
        self.tube.put(sound, self.rate as usize / 4);
        self.sound.clear();
        self.ticks += 1;
        let picture = Arc::new(Picture::of(&self.game));
        {
            let mut now = lock(self.shared);
            now.state = State::Goes;
            now.picture = Some(picture);
            now.number += 1;
            now.fast = fast;
            now.seconds = self.ticks / SECOND;
        }
        // Not all with the same picture.
        match self.ticks % SECOND {
            0 => self.remember(),
            20 => self.write_save(),
            40 if self.ticks % WRITES == 40 => self.write_left(),
            _ => {}
        }
    }

    fn remember(&mut self) {
        let Some(moment) = self.game.moment() else {
            return;
        };
        if self.past.len() > BACK {
            self.past.pop_front();
        }
        self.past.push_back(Moment {
            packed: pack(&moment),
            picture: Arc::new(Picture::of(&self.game)),
        });
    }

    fn write_save(&mut self) {
        let saved = self.game.saved();
        if saved.is_empty() || saved == self.saved {
            return;
        }
        self.saved.clone_from(&saved);
        let first = !std::mem::replace(&mut self.aside, true);
        let (id, folder) = (self.id.clone(), self.folder.clone());
        let _ = self.write.send(Box::new(move || {
            if first {
                folder.copy_save(&id);
            }
            folder.put_save(&id, &saved)
        }));
    }

    fn write_left(&mut self) {
        let Some(moment) = self.game.moment() else {
            return;
        };
        let picture = Picture::of(&self.game);
        let (id, folder) = (self.id.clone(), self.folder.clone());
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
                Ok(Tell::Spot(at, number)) => {
                    let Some(moment) = self.past.get(at) else {
                        continue;
                    };
                    let (packed, picture) = (moment.packed.clone(), moment.picture.clone());
                    let (id, folder) = (self.id.clone(), self.folder.clone());
                    let _ = self.write.send(Box::new(move || {
                        let moment = unpack(&packed).ok_or(std::io::ErrorKind::InvalidData)?;
                        folder.put_spot(&id, number, &moment, &picture)
                    }));
                }
            }
        }
    }

    /// What came after is gone, also what the game saved in it. The save from before all of it is still aside.
    fn go_back(&mut self, at: usize) {
        if at + 1 < self.past.len() {
            let moment = unpack(&self.past[at].packed);
            if moment.is_some_and(|m| self.game.go_to(&m, true)) {
                self.past.truncate(at + 1);
            } else {
                lock(self.shared).trouble = Some("没能回到那里，从停下的地方继续".into());
            }
        }
        // It is put there again as soon as the game stands.
        self.past.pop_back();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kept::tests::Temporary;
    use crate::kept::Face;
    use crate::tiny;
    use mgba_core::button;

    struct Test {
        own: Temporary,
        held: Arc<Mutex<Option<Held>>>,
    }

    impl Test {
        fn new() -> Test {
            let own = Temporary::new();
            std::fs::write(own.0.join("Game.gba"), tiny::gba()).unwrap();
            Test {
                own,
                held: Arc::new(Mutex::new(Some(Held::default()))),
            }
        }

        fn folder(&self) -> Folder {
            Folder::new(&self.own.0.join("own"))
        }

        fn id(&self) -> String {
            find::id(&tiny::gba())
        }

        fn play(&self, from: From) -> Play {
            let held = self.held.clone();
            let order = Order {
                path: self.own.0.join("Game.gba"),
                id: self.id(),
                from,
                folder: self.folder(),
            };
            Play::new(order, 0, move || *held.lock().unwrap())
        }

        fn hold(&self, held: Option<Held>) {
            *self.held.lock().unwrap() = held;
        }
    }

    fn until(play: &Play, what: impl Fn(&Now) -> bool) -> Now {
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

        play.keep_spot(0, 1);
        play.go(0);
        until(&play, |n| n.state == State::Goes);
        play.stand();
        let stands = until(&play, |n| n.state == State::Stands);
        assert_eq!(stands.past.len(), 1);
        drop(play);
        let folder = test.folder();
        assert_eq!(folder.save(&test.id()).unwrap()[0], 0);
        assert!(folder.left(&test.id()).is_some());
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
        test.hold(Some(a));
        until(&play, |n| point(n, 1) != up);
        // The person went elsewhere.
        test.hold(None);
        until(&play, |n| n.state == State::Stands);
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
