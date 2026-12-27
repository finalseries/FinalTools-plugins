//! What the three who play a song share: the one who speaks with the server, the one who fetches the song, and the one who
//! hands it to Windows.

use std::net::{Shutdown, TcpStream};
use std::sync::mpsc::Sender;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::decode::Hears;
use super::tape::{Frame, Next, Tape};
use super::wire::{State, Stream};
use super::Heard;
use crate::lock;

/// An output nobody plays on is kept open for this long.
const IDLE: Duration = Duration::from_secs(10);
const FRAME: usize = size_of::<Frame>();

/// What became of the room that the output had.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    /// There is something to be heard.
    Music,
    /// It waits for more to come.
    Nothing,
    /// Paused, or nothing is to be played.
    Hold,
    /// What the output has in hand is not wanted any more; then [`Shared::dropped`].
    Drop,
    /// What comes next is not for this output, or nothing does.
    Close,
}

struct Desk {
    tape: Tape,
    /// Goes up with each song that is fetched, and when none is wanted any more.
    turn: u64,
    /// The way to the song's server, to end it from here.
    line: Option<TcpStream>,
    came: u64,
    /// The song that comes has not enough yet: how much that is, and whether it starts by itself then.
    begins: Option<(usize, bool)>,
    goes_on: bool,
    runs: bool,
    /// When it is to start, by the player's clock.
    at: Option<u32>,
    /// Milliseconds of silence, and of music to be left out.
    silence: u32,
    skip: u32,
    loud: Frame,
    /// As it was heard last: a jump would click.
    now: Frame,
    waiting: u32,
    cut: bool,
    late: bool,
    closed: bool,
}

pub struct Shared {
    desk: Mutex<Desk>,
    bell: Condvar,
    says: Sender<Heard>,
    began: Instant,
}

impl Shared {
    pub fn new(says: Sender<Heard>) -> Shared {
        Shared {
            desk: Mutex::new(Desk {
                tape: Tape::default(),
                turn: 0,
                line: None,
                came: 0,
                begins: None,
                goes_on: false,
                runs: false,
                at: None,
                silence: 0,
                skip: 0,
                loud: [1.0; 2],
                now: [0.0; 2],
                waiting: 0,
                cut: false,
                late: false,
                closed: false,
            }),
            bell: Condvar::new(),
            says,
            began: Instant::now(),
        }
    }

    fn clock(&self) -> u32 {
        self.began.elapsed().as_millis() as u32
    }

    fn say(&self, event: &'static [u8; 4]) {
        let _ = self.says.send(Heard::Event(event));
    }

    fn wait<'a>(&self, desk: MutexGuard<'a, Desk>, most: Duration) -> MutexGuard<'a, Desk> {
        let waited = self.bell.wait_timeout(desk, most);
        waited.unwrap_or_else(|e| e.into_inner()).0
    }

    pub fn state(&self) -> State {
        let desk = lock(&self.desk);
        let kept = desk.tape.len() * FRAME;
        State {
            clock: self.clock(),
            came: desk.came,
            kept: kept as u32,
            room: (kept + desk.tape.room() * FRAME) as u32,
            heard: desk.tape.heard(desk.waiting),
        }
    }

    // What the server wants.

    /// Another song comes after what there is. Its number is for [`Self::fetches`].
    pub fn begin(&self, stream: &Stream) -> u64 {
        let mut desk = lock(&self.desk);
        desk.end_line();
        desk.came = 0;
        desk.goes_on = !stream.waits;
        desk.begins = Some((stream.enough, stream.starts));
        desk.turn
    }

    pub fn go_on(&self) {
        lock(&self.desk).goes_on = true;
        self.bell.notify_all();
    }

    /// Nothing of what there is is wanted any more.
    pub fn stop(&self) {
        let mut desk = lock(&self.desk);
        desk.end_line();
        desk.tape.clear();
        (desk.begins, desk.at) = (None, None);
        (desk.silence, desk.skip, desk.waiting) = (0, 0, 0);
        (desk.runs, desk.cut) = (false, true);
        self.bell.notify_all();
    }

    pub fn pause(&self, long: u32) {
        let mut desk = lock(&self.desk);
        match long {
            0 => desk.runs = false,
            long => desk.silence += long,
        }
        self.bell.notify_all();
    }

    pub fn go(&self, at: u32) {
        let mut desk = lock(&self.desk);
        desk.at = (at != 0).then_some(at);
        desk.runs = true;
        self.bell.notify_all();
    }

    pub fn skip(&self, long: u32) {
        lock(&self.desk).skip += long;
    }

    pub fn loud(&self, loud: Frame) {
        lock(&self.desk).loud = loud;
    }

    pub fn close(&self) {
        let mut desk = lock(&self.desk);
        desk.end_line();
        desk.closed = true;
        self.bell.notify_all();
    }

    // What the one who fetches needs.

    /// Whether the song with this number is still the one to be fetched; and the way it comes on, to be ended from here.
    pub fn fetches(&self, turn: u64, line: Option<TcpStream>) -> bool {
        let mut desk = lock(&self.desk);
        let right = desk.turn == turn && !desk.closed;
        if right && line.is_some() {
            desk.line = line;
        }
        right
    }

    /// Waits for the server's word, when the song needs it.
    pub fn may_go_on(&self, turn: u64) -> bool {
        let mut desk = lock(&self.desk);
        while desk.turn == turn && !desk.closed && !desk.goes_on {
            desk = self.wait(desk, IDLE);
        }
        desk.turn == turn && !desk.closed
    }

    /// So many bytes more; false when nobody wants them.
    pub fn came(&self, turn: u64, bytes: usize) -> bool {
        let mut desk = lock(&self.desk);
        let right = desk.turn == turn;
        desk.came += if right { bytes as u64 } else { 0 };
        right
    }

    /// The song is there up to its end, or up to where it broke; false when it was not one.
    pub fn whole(&self, turn: u64, good: bool) {
        let mut desk = lock(&self.desk);
        if desk.turn != turn || desk.closed {
            return;
        }
        desk.line = None;
        if good {
            desk.tape.whole();
            self.start(&mut desk, true);
        } else {
            desk.begins = None;
        }
        self.say(if good { b"STMd" } else { b"STMn" });
        self.bell.notify_all();
    }

    /// Lets the song start when there is enough of it.
    fn start(&self, desk: &mut Desk, all: bool) {
        let Some((enough, by_itself)) = desk.begins else {
            return;
        };
        if all || desk.came >= enough as u64 || desk.tape.room() == 0 {
            desk.begins = None;
            match by_itself {
                true => desk.runs = true,
                false => self.say(b"STMl"),
            }
            self.bell.notify_all();
        }
    }

    // What the output needs.

    /// Waits until there is something to be heard, and tells its rate; none when it is over for good.
    pub fn wanted(&self) -> Option<u32> {
        let mut desk = lock(&self.desk);
        loop {
            if desk.closed {
                return None;
            }
            (desk.cut, desk.waiting) = (false, 0);
            if desk.runs {
                match desk.next() {
                    Next::Some(rate) => return Some(rate),
                    Next::Late => {}
                    Next::Over => self.over(&mut desk),
                }
            }
            desk = self.wait(desk, IDLE);
        }
    }

    /// Waits while nothing is to be heard, but not for long; none when it took too long.
    pub fn wanted_soon(&self) -> Option<()> {
        let by = Instant::now() + IDLE;
        let mut desk = lock(&self.desk);
        while !desk.runs && !desk.cut && !desk.closed {
            let left = by.checked_duration_since(Instant::now())?;
            desk = self.wait(desk, left);
        }
        Some(())
    }

    pub fn rest(&self, long: Duration) {
        let desk = lock(&self.desk);
        if !desk.closed {
            drop(self.wait(desk, long));
        }
    }

    pub fn dropped(&self) {
        lock(&self.desk).cut = false;
    }

    fn over(&self, desk: &mut Desk) {
        if std::mem::take(&mut desk.runs) {
            self.say(b"STMu");
        }
    }

    /// Fills the room of an output for this rate, which has `waiting` frames in hand; and how much of it.
    pub fn fill(&self, rate: u32, waiting: u32, to: &mut [Frame]) -> (Fill, usize) {
        let mut desk = lock(&self.desk);
        let desk = &mut *desk;
        if desk.closed {
            return (Fill::Close, 0);
        }
        if desk.cut {
            return (Fill::Drop, 0);
        }
        desk.waiting = waiting;
        if !desk.runs {
            return (Fill::Hold, 0);
        }
        let frames = |ms: u32| (u64::from(ms) * u64::from(rate) / 1000) as usize;
        let mut count = 0;
        // Silence is what the output is given already.
        if let Some(at) = desk.at {
            let left = at.wrapping_sub(self.clock());
            // Behind the clock, or so far before it that it means the same.
            if left == 0 || left > 60_000 {
                desk.at = None;
            } else {
                let wanted = frames(left).saturating_sub(waiting as usize);
                count = wanted.min(to.len());
                if count > 0 || wanted == 0 && waiting > 0 {
                    if wanted <= to.len() {
                        desk.at = None;
                    }
                    return (Fill::Music, count);
                }
                desk.at = None;
            }
        }
        if desk.silence > 0 {
            count = frames(desk.silence).min(to.len());
            desk.silence -= (count as u64 * 1000 / u64::from(rate)).min(desk.silence.into()) as u32;
            if count < to.len() {
                desk.silence = 0;
            }
        }
        while count < to.len() {
            match desk.next() {
                Next::Some(r) if r == rate => {
                    if desk.skip > 0 {
                        desk.tape.take(frames(desk.skip), &mut |_| {});
                        desk.skip = 0;
                        continue;
                    }
                    let room = &mut to[count..];
                    let step = 1.0 / room.len() as f32;
                    let from = desk.now;
                    let loud = desk.loud;
                    let mut n = 0;
                    let first = desk.tape.take(room.len(), &mut |frame| {
                        let part = (n + 1) as f32 * step;
                        for side in 0..2 {
                            let now = from[side] + (loud[side] - from[side]) * part;
                            room[n][side] = frame[side] * now;
                        }
                        n += 1;
                    });
                    let part = n as f32 * step;
                    desk.now = [0, 1].map(|s| from[s] + (loud[s] - from[s]) * part);
                    count += n;
                    desk.late = false;
                    if first {
                        self.say(b"STMs");
                    }
                }
                // The output for the next song is another one.
                Next::Some(_) if waiting == 0 && count == 0 => return (Fill::Close, 0),
                Next::Some(_) => break,
                Next::Late => {
                    if !std::mem::replace(&mut desk.late, true) {
                        self.say(b"STMo");
                    }
                    break;
                }
                Next::Over => {
                    if waiting == 0 && count == 0 {
                        self.over(desk);
                        return (Fill::Hold, 0);
                    }
                    break;
                }
            }
        }
        desk.waiting = waiting + count as u32;
        self.bell.notify_all();
        let heard = count > 0 || waiting > 0;
        (if heard { Fill::Music } else { Fill::Nothing }, count)
    }
}

impl Desk {
    /// As the tape has it; but it is not over when another song is on its way.
    fn next(&mut self) -> Next {
        match self.tape.next() {
            Next::Over if self.begins.is_some() => Next::Late,
            next => next,
        }
    }

    fn end_line(&mut self) {
        self.turn += 1;
        if let Some(line) = self.line.take() {
            let _ = line.shutdown(Shutdown::Both);
        }
    }
}

/// Puts the song with one number on the desk.
pub struct Puts<'a> {
    pub desk: &'a Shared,
    pub turn: u64,
    /// Whether it was a song.
    pub good: bool,
}

impl Hears for Puts<'_> {
    fn rate(&mut self, rate: u32) {
        let mut desk = lock(&self.desk.desk);
        if desk.turn == self.turn {
            desk.tape.song(rate);
            self.good = true;
        }
    }

    fn frames(&mut self, mut frames: &[Frame]) -> bool {
        let mut desk = lock(&self.desk.desk);
        while desk.turn == self.turn && !desk.closed {
            let (now, later) = frames.split_at(desk.tape.room().min(frames.len()));
            desk.tape.add(now);
            self.desk.start(&mut desk, false);
            self.desk.bell.notify_all();
            frames = later;
            if frames.is_empty() {
                return true;
            }
            desk = self.desk.wait(desk, IDLE);
        }
        false
    }
}
