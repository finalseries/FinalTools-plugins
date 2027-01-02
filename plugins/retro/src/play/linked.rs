//! A game for two: this computer runs the other person's console too, and both go on by a picture as soon as the buttons of both
//! are there. It stands while either of the two does.

use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::time::{Duration, Instant};

use lang::Text;
use mgba_core::{Clock, Game, Pair};

use super::{find, fresh, lock, Next, Table, Tell};
use crate::hands::Held;
use crate::link::{Deal, End, Link};
use crate::when;

/// How many pictures there are between two times that the two are compared.
const COMPARES: u32 = 60;
/// How long a wait is before it is said, and how long at a time.
const LONG: Duration = Duration::from_millis(400);
const WAIT: Duration = Duration::from_millis(8);
/// How long whoever stops waits until the other one knows, and until the two were compared for the last time. The other's link says
/// so at once, whatever the game does there. After this the two do not reach each other, and nothing could bring them to the same
/// picture, or the game there hangs, and gets there by itself.
const GIVES: Duration = Duration::from_secs(2);
/// How much longer a picture is seen for each that this computer is ahead, so that the other need not be waited for, and at most.
const EASE: f64 = 0.01;
const MOST: f64 = 0.03;

const WAITS: Text = Text::new("等对方的画面跟上…", "Waiting for the other PC to catch up…");
const STANDS: Text = Text::new(
    "对方暂停了，等对方回来",
    "Your friend paused. Waiting for them to come back",
);

/// The friend has the one from before, and the two would not stay the same.
pub const CHANGED: Text = Text::new(
    "等朋友的时候，这个游戏的存档变了，所以没有开始。请再联机一次",
    "This game’s save changed while you waited, so the session didn’t start. Connect again",
);

/// Why the two do not play together any more.
pub fn words(end: End) -> Text {
    match end {
        End::Offline => Text::new(
            "这台电脑没有连上网络",
            "This PC isn’t connected to the internet",
        ),
        End::Left => Text::new("对方结束了联机", "Your friend ended the session"),
        End::Gone => Text::new(
            "和对方断开了，联机已结束",
            "The connection to your friend was lost, so the session ended",
        ),
        // The page where the two meet says more.
        End::Lacks(..) => Text::new(
            "对方玩的那个游戏，你的游戏库里没有一样的文件。两边都要有两个人玩的游戏",
            "Your library doesn’t have a file that matches your friend’s game. You both need the games you’re both playing",
        ),
        End::Lacked(_) => Text::new(
            "你的这个游戏，对方的游戏库里没有一样的文件。两边都要有两个人玩的游戏",
            "Your friend’s library doesn’t have a file that matches your game. You both need the games you’re both playing",
        ),
        End::Version => Text::new(
            "两边的「复古游戏」版本不一样，都更新到最新再试",
            "You have different versions of Retro Games. Update both, then try again",
        ),
        End::Apart => Text::new(
            "两边的游戏对不上了，联机已结束。进度都还在",
            "The two games got out of step, so the session ended. Your progress is kept",
        ),
        End::Stuck => Text::new(
            "连上了对方，但存档传不过去。换一个网络再试",
            "You’re connected, but the saves can’t get through. Try another network",
        ),
    }
}

/// The person's console.
pub enum Seat {
    Alone(Game),
    Linked(Box<Linked>),
}

impl Seat {
    pub fn own(&self) -> &Game {
        match self {
            Seat::Alone(game) => game,
            Seat::Linked(l) => l.pair.peek(l.deal.seat),
        }
    }

    /// To run it or to take it elsewhere by itself. With a cable nobody does.
    pub fn alone(&mut self) -> &mut Game {
        match self {
            Seat::Alone(game) => game,
            Seat::Linked(_) => unreachable!("asked by is_linked"),
        }
    }

    pub fn is_linked(&self) -> bool {
        matches!(self, Seat::Linked(_))
    }

    /// Switches it off. What it has saved in the end.
    pub fn end(self) -> Vec<u8> {
        match self {
            Seat::Alone(game) => game.end(),
            Seat::Linked(l) => {
                // The other one is told first: this may take a while.
                drop(l.link);
                l.pair.part(l.deal.seat).end()
            }
        }
    }
}

pub struct Linked {
    pair: Pair,
    link: Link,
    deal: Deal,
    /// The next picture, and the first whose buttons of this person were not told yet.
    at: u32,
    told: u32,
    /// What this person had held, for the pictures that are still to come.
    own: std::collections::VecDeque<u16>,
    /// Since when it is to be left where both are at the same picture.
    settles: Option<Instant>,
    /// What the other console is heard as. Nobody hears it.
    unheard: Vec<[i16; 2]>,
}

impl Linked {
    pub fn new(own: Game, link: Link) -> Result<Linked, Text> {
        let deal = match (link.deal(), link.ends()) {
            (Some(deal), _) => deal,
            (None, end) => return Err(words(end.unwrap_or(End::Gone))),
        };
        // The library may be older than the file.
        let rom = find::read(&deal.path).ok().flatten();
        let rom = rom.filter(|rom| find::id(rom) == deal.id);
        let rom = rom.ok_or(Text::new(
            "打不开对方玩的那个游戏的文件，它可能被移走或换掉了",
            "Couldn’t open your friend’s game. Its file may have been moved or replaced",
        ))?;
        let other = Game::open(rom, &deal.save).ok_or(Text::new(
            "这个文件不是能玩的游戏",
            "This file isn’t a game that can be played",
        ))?;
        // By what each found where its save is from: the same on both computers, wherever they are.
        let clock = |late: i64| {
            // Neither is out of bounds: the link and the game see to it.
            let (says, ahead) = when::from_the_wall(deal.clock - late * 1000);
            Clock { says, ahead, late }
        };
        let clocks = [clock(own.late()), clock(deal.late)];
        let (games, clocks) = match deal.seat {
            0 => ([own, other], clocks),
            _ => ([other, own], [clocks[1], clocks[0]]),
        };
        let pair = Pair::new(games, clocks).ok_or(Text::new(
            "只有 GBA 的游戏能联机",
            "Only GBA games can be played together",
        ))?;
        let mut linked = Linked {
            pair,
            link,
            deal,
            at: 0,
            told: 0,
            own: Default::default(),
            settles: None,
            unheard: Vec::new(),
        };
        // Nobody had anything held before it began.
        (0..linked.deal.delay).for_each(|_| linked.tell(0));
        Ok(linked)
    }

    fn tell(&mut self, buttons: u16) {
        self.link.put(buttons);
        self.own.push_back(buttons);
        self.told += 1;
    }
}

impl<H: FnMut() -> Option<Held>> Table<'_, H> {
    fn linked(&mut self) -> &mut Linked {
        match &mut self.seat {
            Seat::Linked(linked) => linked,
            Seat::Alone(_) => unreachable!("asked by is_linked"),
        }
    }

    /// Plays one picture of both with what the other one has held. How long it is to be seen.
    fn both(&mut self, others: u16) -> Duration {
        let linked = self.linked();
        let own = linked.own.pop_front().unwrap_or_default();
        let seat = linked.deal.seat;
        let down = if seat == 0 {
            [own, others]
        } else {
            [others, own]
        };
        if !linked.pair.frame(down) {
            linked.link.parts();
            return Duration::ZERO;
        }
        linked.pair.peek(1 - seat).take_sound(&mut linked.unheard);
        linked.unheard.clear();
        if linked.at.is_multiple_of(COMPARES) {
            let mark = linked.pair.mark();
            linked.link.mark(linked.at, mark);
        }
        linked.at += 1;
        self.hear(1);
        self.show(own, false)
    }

    /// What is still to be played while somebody stands, or after the end, so that both are at the same picture. Whether there was
    /// any.
    fn catches_up(&mut self) -> bool {
        let mut any = false;
        loop {
            let linked = self.linked();
            let Some(others) = linked.link.take(linked.at, Duration::ZERO) else {
                return any;
            };
            let long = self.both(others);
            self.alarm.wait(Instant::now() + long);
            any = true;
        }
    }

    /// This one stands. Until it is sure that the other one gets to the same picture, also when it is left alone now.
    /// Whether anything was played for that.
    fn settles(&mut self) -> bool {
        let began = *self.linked().settles.get_or_insert_with(Instant::now);
        let mut any = false;
        loop {
            any |= self.catches_up();
            if self.linked().link.settled() || began.elapsed() > GIVES {
                return any;
            }
            std::thread::sleep(WAIT);
        }
    }

    pub(super) fn goes_linked(&mut self, tells: &Receiver<Tell>) -> Next {
        let mut stale = self.begins();
        self.linked().settles = None;
        self.linked().link.stand(false);
        let mut due = Instant::now();
        let mut since = None;
        let next = loop {
            match tells.try_recv() {
                Ok(Tell::Stand) => break Next::Stand,
                Ok(Tell::End) | Err(TryRecvError::Disconnected) => break Next::End,
                Ok(Tell::Spot(_, _, done)) => done(false),
                Ok(Tell::Go(_)) | Err(TryRecvError::Empty) => {}
            }
            let Some(held) = (self.hands)().and_then(|held| fresh(&mut stale, held)) else {
                break Next::Stand;
            };
            let linked = self.linked();
            if linked.link.ends().is_some() {
                break Next::Stand;
            }
            // More than one after a stop, when some were played and none were given.
            while linked.told <= linked.at + linked.deal.delay {
                linked.tell(held.buttons);
            }
            // There are none either while the other one stands, whatever it gave before: see `Link::take`.
            let Some(others) = linked.link.take(linked.at, WAIT) else {
                let waits = *since.get_or_insert_with(Instant::now);
                let stands = linked.link.friend().stands;
                if stands || waits.elapsed() > LONG {
                    lock(self.shared).waits = Some(if stands { STANDS } else { WAITS });
                }
                continue;
            };
            since = None;
            let long = self.both(others);
            let ahead = self.linked().link.friend().ahead;
            let ease = (ahead * EASE).clamp(0., MOST);
            due += long.mul_f64(1. + self.bend() + ease);
            // After a wait: not all of it at once.
            due = due.max(Instant::now() - Duration::from_millis(50));
            self.alarm.wait(due);
        };
        self.linked().link.stand(true);
        self.settles();
        self.apart();
        self.rests_linked();
        next
    }

    /// All of it is written down as it is now. Nobody goes back in a game for two: the other would have to as well.
    fn rests_linked(&mut self) {
        self.past.clear();
        self.rests();
    }

    /// Says why it has ended, if it has.
    fn apart(&mut self) {
        if let Some(end) = self.linked().link.ends() {
            lock(self.shared).apart.get_or_insert(words(end));
        }
    }

    pub(super) fn stands_linked(&mut self, tells: &Receiver<Tell>) -> Next {
        loop {
            // The other one may have got further before it heard of it.
            if self.catches_up() {
                self.rests_linked();
            }
            self.apart();
            match tells.recv_timeout(Duration::from_millis(50)) {
                Err(RecvTimeoutError::Timeout) | Ok(Tell::Stand) => {}
                Err(RecvTimeoutError::Disconnected) | Ok(Tell::End) => {
                    if self.settles() {
                        self.rests_linked();
                    }
                    return Next::End;
                }
                Ok(Tell::Go(_)) => return Next::Go,
                Ok(Tell::Spot(_, _, done)) => done(false),
            }
        }
    }
}

#[cfg(test)]
mod tests;
