//! What the three who play a song share: the one who speaks with the server, the one who fetches the song, and the one who
//! hands it to Windows.

use std::collections::VecDeque;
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

/// What something that happened is about.
#[derive(Clone, Copy, Debug)]
pub enum Of {
    /// The song with this number, as it comes.
    Song(u64),
    /// What is heard, after so many stops.
    Sound(u64),
}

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

/// A time that is counted in frames once it is known how long one is.
#[derive(Default)]
struct Span {
    ms: u32,
    frames: usize,
    rate: u32,
}

impl Span {
    fn add(&mut self, ms: u32) {
        self.ms = self.ms.saturating_add(ms);
    }

    /// The frames of it that are left, with so many a second.
    fn at(&mut self, rate: u32) -> &mut usize {
        let to = |count: u64, of: u32| (count * u64::from(rate) / u64::from(of.max(1))) as usize;
        if self.rate != rate {
            self.frames = to(self.frames as u64, self.rate);
            self.rate = rate;
        }
        self.frames += to(std::mem::take(&mut self.ms).into(), 1000);
        &mut self.frames
    }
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
    /// The person's word: a song that has enough now does not start by itself.
    paused: bool,
    /// The song that comes waits for the server's word.
    held: bool,
    /// How often all of it was dropped.
    stops: u64,
    /// When it is to start, by the player's clock.
    at: Option<u32>,
    /// Silence that is still to come, and music to be left out.
    silence: Span,
    skip: Span,
    loud: Frame,
    /// As it was heard last: a jump would click.
    now: Frame,
    /// Frames the output has in hand, or had when it went away.
    waiting: u32,
    /// These as they came, and how many of the last of them are to be given to another output first.
    hand: VecDeque<Frame>,
    again: usize,
    /// How many were given to be heard, and which of them songs begin with that the server is not told of yet: an output that
    /// has much in hand is far from having them heard.
    gave: u64,
    firsts: VecDeque<u64>,
    /// The output is a TV, which makes it as loud as it is to be by itself.
    far: bool,
    /// The rate of the last output.
    rate: u32,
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
                paused: false,
                held: false,
                stops: 0,
                at: None,
                silence: Span::default(),
                skip: Span::default(),
                loud: [1.0; 2],
                now: [0.0; 2],
                waiting: 0,
                hand: VecDeque::new(),
                again: 0,
                gave: 0,
                firsts: VecDeque::new(),
                far: false,
                rate: 0,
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

    /// Something happened to what is heard.
    fn say(&self, desk: &Desk, event: &'static [u8; 4]) {
        let _ = self.says.send(Heard::Event(event, Of::Sound(desk.stops)));
    }

    /// Whether that is still about what the server knows of.
    pub fn counts(&self, of: Of) -> bool {
        let desk = lock(&self.desk);
        match of {
            Of::Song(turn) => desk.turn == turn,
            Of::Sound(stops) => desk.stops == stops,
        }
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
        desk.held = !stream.starts;
        // One that comes after what is paused is part of that.
        desk.paused &= desk.waiting > 0 || desk.tape.next() != Next::Over;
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
        (desk.silence, desk.skip, desk.waiting) = Default::default();
        desk.hand.clear();
        desk.firsts.clear();
        desk.again = 0;
        (desk.runs, desk.paused, desk.cut) = (false, false, true);
        desk.stops += 1;
        self.bell.notify_all();
    }

    pub fn pause(&self, long: u32) {
        let mut desk = lock(&self.desk);
        match long {
            0 => (desk.runs, desk.paused) = (false, true),
            long => desk.silence.add(long),
        }
        self.bell.notify_all();
    }

    pub fn go(&self, at: u32) {
        let mut desk = lock(&self.desk);
        desk.at = (at != 0).then_some(at);
        (desk.runs, desk.paused, desk.held) = (true, false, false);
        desk.tape.go();
        self.bell.notify_all();
    }

    pub fn skip(&self, long: u32) {
        lock(&self.desk).skip.add(long);
    }

    pub fn loud(&self, loud: Frame) {
        lock(&self.desk).loud = loud;
    }

    /// How loud it is to be, for an output that makes it so by itself: the louder side.
    pub fn is_loud(&self) -> f32 {
        let desk = lock(&self.desk);
        desk.loud[0].max(desk.loud[1]).clamp(0.0, 1.0)
    }

    /// The output is a TV from here on, or this computer's.
    pub fn is_far(&self, far: bool) {
        let mut desk = lock(&self.desk);
        if std::mem::replace(&mut desk.far, far) != far {
            // From nothing, so that it does not click.
            desk.now = [0.0; 2];
        }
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

    /// The song is there up to its end; or, when it is not `good`, up to where it could not be read any more.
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
            desk.tape.broke();
            // What came of it is still heard, when that is not up to the server.
            match desk.tape.next() {
                Next::Some(_) if !desk.held => self.start(&mut desk, true),
                _ => desk.begins = None,
            }
        }
        let event = if good { b"STMd" } else { b"STMn" };
        let _ = self.says.send(Heard::Event(event, Of::Song(turn)));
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
                true => desk.runs |= !desk.paused,
                false => drop(self.says.send(Heard::Event(b"STMl", Of::Song(desk.turn)))),
            }
            self.bell.notify_all();
        }
    }

    // What the output needs.

    /// Waits until there is something to be heard, and tells its rate; none when it is over for good.
    pub fn wanted(&self) -> Option<u32> {
        let mut desk = lock(&self.desk);
        // An output that went away had this in hand, and nobody heard it.
        desk.again = desk.hand.len();
        loop {
            if desk.closed {
                return None;
            }
            desk.cut = false;
            if desk.runs && desk.again > 0 {
                return Some(desk.rate);
            }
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
            self.say(desk, b"STMu");
        }
    }

    /// An output has `waiting` frames in hand still: what it had before them was heard, also when it goes away right now.
    pub fn holds(&self, waiting: u32) {
        self.held(&mut lock(&self.desk), waiting);
    }

    fn held(&self, desk: &mut Desk, waiting: u32) {
        desk.holds(waiting);
        let heard = desk.gave - u64::from(desk.waiting);
        while desk.firsts.pop_front_if(|first| *first < heard).is_some() {
            self.say(desk, b"STMs");
        }
    }

    /// A song begins `after` so many frames of what is given just now.
    fn first(&self, desk: &mut Desk, after: usize) {
        match desk.far {
            true => desk.firsts.push_back(desk.gave + after as u64),
            false => self.say(desk, b"STMs"),
        }
    }

    /// Whether all that there is was given to be heard, and nothing comes after it for now.
    pub fn is_given(&self) -> bool {
        let mut desk = lock(&self.desk);
        desk.again == 0 && desk.next() == Next::Over
    }

    /// Fills the room of an output for this rate, which has `waiting` frames in hand; and how much of it. Without room it
    /// only tells whether that is to be heard.
    pub fn fill(&self, rate: u32, waiting: u32, to: &mut [Frame]) -> (Fill, usize) {
        let mut desk = lock(&self.desk);
        let desk = &mut *desk;
        desk.rate = rate;
        self.held(desk, waiting);
        let given = if desk.again > 0 && desk.runs && !desk.cut && !desk.closed {
            let from = desk.hand.len() - desk.again;
            let count = desk.again.min(to.len());
            for (to, frame) in to.iter_mut().zip(desk.hand.range(from..)) {
                *to = *frame;
            }
            desk.again -= count;
            (Fill::Music, count)
        } else {
            let (fill, count) = self.next(desk, rate, waiting, to);
            desk.hand.extend(&to[..count]);
            desk.waiting += count as u32;
            desk.gave += count as u64;
            (fill, count)
        };
        if !desk.far {
            desk.swell(to, given.1);
        }
        given
    }

    fn next(&self, desk: &mut Desk, rate: u32, waiting: u32, to: &mut [Frame]) -> (Fill, usize) {
        if desk.closed {
            return (Fill::Close, 0);
        }
        if desk.cut {
            return (Fill::Drop, 0);
        }
        if !desk.runs {
            return (Fill::Hold, 0);
        }
        let frames = |ms: u32| (u64::from(ms) * u64::from(rate) / 1000) as usize;
        // Silence is what the output is given already.
        if let Some(at) = desk.at.filter(|_| !to.is_empty()) {
            let left = at.wrapping_sub(self.clock());
            // Behind the clock, or so far before it that it means the same.
            if left == 0 || left > 60_000 {
                desk.at = None;
            } else {
                let wanted = frames(left).saturating_sub(waiting as usize);
                let count = wanted.min(to.len());
                if count > 0 || wanted == 0 && waiting > 0 {
                    if wanted <= to.len() {
                        desk.at = None;
                    }
                    return (Fill::Music, count);
                }
                desk.at = None;
            }
        }
        let silence = desk.silence.at(rate);
        let mut count = (*silence).min(to.len());
        *silence -= count;
        while count < to.len() {
            match desk.next() {
                Next::Some(r) if r == rate => {
                    let skip = desk.skip.at(rate);
                    if *skip > 0 {
                        let (skipped, first) = desk.tape.take(*skip, &mut |_| {});
                        *skip -= skipped;
                        if first {
                            self.first(desk, count);
                        }
                        continue;
                    }
                    let mut room = to[count..].iter_mut();
                    let (came, first) = desk.tape.take(room.len(), &mut |frame| {
                        if let Some(to) = room.next() {
                            *to = frame;
                        }
                    });
                    desk.late = false;
                    if first {
                        self.first(desk, count);
                    }
                    count += came;
                }
                // The output for the next song is another one.
                Next::Some(_) if waiting == 0 && count == 0 => return (Fill::Close, 0),
                Next::Some(_) => break,
                Next::Late => {
                    if !std::mem::replace(&mut desk.late, true) {
                        self.say(desk, b"STMo");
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
        self.bell.notify_all();
        let heard = count > 0 || waiting > 0;
        (if heard { Fill::Music } else { Fill::Nothing }, count)
    }
}

impl Desk {
    fn holds(&mut self, waiting: u32) {
        let kept = waiting as usize + self.again;
        self.hand.drain(..self.hand.len().saturating_sub(kept));
        self.waiting = kept as u32;
    }

    /// Makes so many of these as loud as they are to be. What it was before is left little by little, with all the room.
    fn swell(&mut self, to: &mut [Frame], count: usize) {
        let step = 1.0 / to.len().max(1) as f32;
        let (from, loud) = (self.now, self.loud);
        let at = |n: usize| [0, 1].map(|s| from[s] + (loud[s] - from[s]) * n as f32 * step);
        for (n, frame) in to[..count].iter_mut().enumerate() {
            let now = at(n + 1);
            *frame = [frame[0] * now[0], frame[1] * now[1]];
        }
        self.now = at(count);
    }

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
    /// Whether anything of it is to be heard.
    pub good: bool,
}

impl Hears for Puts<'_> {
    fn rate(&mut self, rate: u32) {
        let mut desk = lock(&self.desk.desk);
        if desk.turn == self.turn {
            let held = desk.held;
            desk.tape.song(rate, held);
        }
    }

    fn frames(&mut self, mut frames: &[Frame]) -> bool {
        let mut desk = lock(&self.desk.desk);
        while desk.turn == self.turn && !desk.closed {
            let (now, later) = frames.split_at(desk.tape.room().min(frames.len()));
            desk.tape.add(now);
            self.good |= !now.is_empty();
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

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{channel, Receiver};

    use super::*;
    use crate::here::wire::Form;

    const RATE: u32 = 48000;

    struct Test {
        desk: Shared,
        heard: Receiver<Heard>,
        turn: u64,
    }

    impl Test {
        fn new() -> Test {
            let (says, heard) = channel();
            let (desk, turn) = (Shared::new(says), 0);
            Test { desk, heard, turn }
        }

        /// A song of so many frames, each with its number, is all there.
        fn song(&mut self, starts: bool, frames: usize) {
            self.begin(starts);
            self.puts(0, frames);
            self.desk.whole(self.turn, true);
        }

        fn begin(&mut self, starts: bool) {
            self.turn = self.desk.begin(&Stream {
                form: Form::Flac,
                starts,
                waits: false,
                enough: 1,
                host: None,
                port: 9000,
                request: vec![],
            });
            self.puts_all(|puts| puts.rate(RATE));
        }

        fn puts(&self, from: usize, frames: usize) {
            let frames: Vec<Frame> = (from..from + frames).map(|n| [n as f32; 2]).collect();
            self.puts_all(|puts| assert!(puts.frames(&frames)));
        }

        fn puts_all(&self, does: impl FnOnce(&mut Puts)) {
            does(&mut Puts {
                desk: &self.desk,
                turn: self.turn,
                good: false,
            });
        }

        /// What an output with this room and so much in hand gets.
        fn fill(&self, room: usize, waiting: u32) -> (Fill, Vec<f32>) {
            let mut to = vec![[0.0; 2]; room];
            let (fill, count) = self.desk.fill(RATE, waiting, &mut to);
            (fill, to[..count].iter().map(|f| f[0]).collect())
        }

        fn events(&self) -> Vec<&str> {
            let events = self.heard.try_iter().filter_map(|h| match h {
                Heard::Event(event, of) if self.desk.counts(of) => std::str::from_utf8(event).ok(),
                _ => None,
            });
            events.collect()
        }
    }

    /// The first `fill` makes it as loud as it is to be.
    fn loud(test: &Test) {
        lock(&test.desk.desk).now = [1.0; 2];
    }

    #[test]
    fn a_pause_is_kept_when_the_next_song_comes() {
        let mut test = Test::new();
        test.song(true, 100);
        loud(&test);
        assert_eq!(test.fill(50, 0).0, Fill::Music);
        test.desk.pause(0);
        test.song(true, 100);
        assert_eq!(test.fill(50, 0), (Fill::Hold, vec![]));
        test.desk.go(0);
        let (_, heard) = test.fill(100, 0);
        assert_eq!((heard[0], heard[49], heard[50]), (50.0, 99.0, 0.0));
        // Also of a song that had not enough when it was paused.
        test.desk.stop();
        test.desk.dropped();
        let enough = |test: &Test, n| lock(&test.desk.desk).begins = Some((n, true));
        test.begin(true);
        enough(&test, 1000);
        test.desk.pause(0);
        test.desk.came(test.turn, 2000);
        test.puts(0, 10);
        assert_eq!(test.fill(50, 0).0, Fill::Hold);
        // Nothing is paused any more once it was stopped.
        test.desk.stop();
        test.desk.dropped();
        test.song(true, 10);
        assert_eq!(test.fill(50, 0).0, Fill::Music);
    }

    #[test]
    fn a_song_that_waits_for_the_word_does_not_follow_by_itself() {
        let mut test = Test::new();
        test.song(true, 10);
        test.song(false, 10);
        assert_eq!(test.fill(50, 0).1.len(), 10);
        assert_eq!(test.fill(50, 5), (Fill::Music, vec![]));
        assert_eq!(test.events(), ["STMl", "STMd", "STMs"]);
        assert_eq!(test.fill(50, 0).0, Fill::Hold);
        assert_eq!(test.events(), ["STMu"]);
        test.desk.go(0);
        assert_eq!(test.fill(50, 0).1.len(), 10);
        // With the word in time there is no gap.
        test.song(false, 10);
        test.desk.go(0);
        assert_eq!(test.fill(50, 0).1.len(), 10);
    }

    #[test]
    fn silence_and_what_is_left_out_are_as_long_as_was_said() {
        let mut test = Test::new();
        test.song(true, 1000);
        loud(&test);
        test.desk.pause(3);
        let mut heard = Vec::new();
        for _ in 0..10 {
            heard.extend(test.fill(20, 0).1);
        }
        assert!(heard[..144].iter().all(|f| *f == 0.0));
        assert_eq!((heard[145], heard[199]), (1.0, 55.0));
        test.desk.stop();
        test.desk.dropped();
        test.begin(true);
        test.desk.came(test.turn, 1);
        test.puts(0, 100);
        // 480 frames, of which 100 are there.
        test.desk.skip(10);
        assert_eq!(test.fill(50, 0), (Fill::Nothing, vec![]));
        test.puts(100, 400);
        assert_eq!(test.fill(50, 0).1[..2], [480.0, 481.0]);
    }

    #[test]
    fn what_an_output_had_in_hand_when_it_went_away_is_heard_by_the_next() {
        let mut test = Test::new();
        test.song(true, 4800);
        loud(&test);
        test.fill(480, 0);
        // With some silence in between, as it was given.
        test.desk.pause(1);
        assert_eq!(test.fill(100, 300).1[47..50], [0.0, 480.0, 481.0]);
        assert_eq!(test.fill(0, 350).0, Fill::Music);
        let heard = test.desk.state().heard;
        assert_eq!(test.desk.wanted(), Some(RATE));
        assert_eq!(test.desk.state().heard, heard);
        // It is given in two pieces, and what is new comes after that.
        let first = test.fill(300, 0).1;
        assert_eq!((first.len(), first[0], first[249]), (300, 230.0, 479.0));
        let more = test.fill(300, 290).1;
        assert_eq!((more.len(), more[0], more[49]), (50, 482.0, 531.0));
        assert_eq!(test.fill(10, 340).1[0], 532.0);
        // What was heard before it went away is not heard again.
        test.desk.holds(4);
        assert_eq!(test.desk.wanted(), Some(RATE));
        assert_eq!(test.fill(10, 0).1, [538.0, 539.0, 540.0, 541.0]);
        test.fill(0, 0);
        test.desk.pause(0);
        test.desk.go(0);
        assert_eq!(test.desk.wanted(), Some(RATE));
        assert_eq!(test.fill(10, 0).1[0], 542.0);
    }

    #[test]
    fn what_is_left_out_is_as_long_at_another_rate() {
        let mut span = Span::default();
        span.add(100);
        assert_eq!(*span.at(48000), 4800);
        *span.at(48000) -= 960;
        assert_eq!(*span.at(96000), 7680, "80 ms");
    }

    #[test]
    fn a_pause_is_kept_while_the_last_of_a_song_is_in_the_outputs_hand() {
        let mut test = Test::new();
        test.song(true, 100);
        test.fill(100, 0);
        // It gives nothing more, but is to be heard.
        assert_eq!(test.fill(0, 100), (Fill::Music, vec![]));
        test.desk.pause(0);
        assert_eq!(test.fill(0, 60).0, Fill::Hold);
        test.song(true, 100);
        assert_eq!(test.fill(50, 60).0, Fill::Hold);
        test.desk.go(0);
        assert_eq!(test.fill(50, 60).1.len(), 50);
    }

    #[test]
    fn a_song_that_broke_is_heard_as_far_as_it_came() {
        let mut test = Test::new();
        test.begin(false);
        test.desk.whole(test.turn, false);
        assert_eq!(test.events(), ["STMn"]);
        test.begin(false);
        lock(&test.desk.desk).begins = Some((1000, false));
        test.puts(0, 10);
        test.desk.whole(test.turn, false);
        assert_eq!(test.events(), ["STMn"], "it is not up to be started");
        test.begin(true);
        test.puts(0, 10);
        test.desk.whole(test.turn, false);
        assert_eq!(test.fill(50, 0).1.len(), 10);
        assert_eq!(test.events(), ["STMn", "STMs"]);
        test.fill(50, 0);
        assert_eq!(test.events(), ["STMu"]);
    }

    #[test]
    fn what_came_of_a_song_that_was_taken_back_does_not_count() {
        let mut test = Test::new();
        test.song(true, 10);
        test.fill(50, 0);
        test.desk.stop();
        assert_eq!(test.events(), [""; 0]);
        let old = test.turn;
        test.song(true, 10);
        assert!(!test.desk.counts(Of::Song(old)) && !test.desk.fetches(old, None));
    }
}
