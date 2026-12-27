//! What came of the music and was not heard yet, song after song without a gap.

use std::collections::VecDeque;

/// Left and right, from -1 to 1.
pub type Frame = [f32; 2];
/// As much is kept as is heard in this many seconds: enough for a network that stops for a moment.
const SECONDS: usize = 5;
/// And of what was given away, a quarter of a second: more than an output has in hand.
const PAST: usize = 4;

struct Song {
    rate: u32,
    /// Of what is kept, how much is of this one.
    left: usize,
    /// How much of it was given away to be heard.
    given: u64,
    /// The rest of it will not come any more, or all came.
    whole: bool,
    /// It is not to be heard before [`Tape::go`].
    held: bool,
    began: bool,
}

#[derive(Default)]
pub struct Tape {
    frames: VecDeque<Frame>,
    /// The first one is what is heard.
    songs: VecDeque<Song>,
    /// The last frames of that one that were given away.
    past: VecDeque<Frame>,
}

/// What there is to be heard next.
#[derive(Debug, PartialEq)]
pub enum Next {
    /// Of a song with so many samples a second.
    Some(u32),
    /// It should be there, and is not yet.
    Late,
    /// All was heard, or all up to a song that is held.
    Over,
}

impl Tape {
    /// Another song comes after what there is. What is missing of the one before does not come any more.
    pub fn song(&mut self, rate: u32, held: bool) {
        self.whole();
        self.songs.push_back(Song {
            rate,
            left: 0,
            given: 0,
            whole: false,
            held,
            began: false,
        });
    }

    /// The song that comes is all there.
    pub fn whole(&mut self) {
        if let Some(song) = self.songs.back_mut() {
            song.whole = true;
        }
    }

    /// No song is held any more.
    pub fn go(&mut self) {
        self.songs.iter_mut().for_each(|s| s.held = false);
    }

    /// How many frames may be added now.
    pub fn room(&self) -> usize {
        let rate = self.songs.back().map_or(0, |s| s.rate as usize);
        (rate * SECONDS).saturating_sub(self.frames.len())
    }

    pub fn add(&mut self, frames: &[Frame]) {
        if let Some(song) = self.songs.back_mut() {
            song.left += frames.len();
            self.frames.extend(frames);
        }
    }

    /// Goes on to the next song when one was given away whole.
    pub fn next(&mut self) -> Next {
        while let Some(song) = self.songs.front() {
            if song.held {
                return Next::Over;
            }
            if song.left > 0 {
                return Next::Some(song.rate);
            }
            if !song.whole {
                return Next::Late;
            }
            // The last one stays, and one before a song that is held: how much of it was heard may still be asked.
            if self.songs.get(1).is_none_or(|s| s.held) {
                return Next::Over;
            }
            self.songs.pop_front();
            self.past.clear();
        }
        Next::Over
    }

    /// Up to so many frames of the one song that [`Self::next`] told; how many, and whether the song begins with them.
    pub fn take(&mut self, most: usize, on: &mut dyn FnMut(Frame)) -> (usize, bool) {
        let Some(song) = self.songs.front_mut() else {
            return (0, false);
        };
        let count = most.min(song.left);
        song.left -= count;
        song.given += count as u64;
        for frame in self.frames.drain(..count) {
            self.past.push_back(frame);
            on(frame);
        }
        let old = self.past.len().saturating_sub(song.rate as usize / PAST);
        self.past.drain(..old);
        (
            count,
            count > 0 && !std::mem::replace(&mut song.began, true),
        )
    }

    /// The last of what was given away was not heard, and is to be heard again. Not what was of the song before.
    pub fn back(&mut self, count: u32) {
        let Some(song) = self.songs.front_mut() else {
            return;
        };
        let count = self.past.len().min(count as usize);
        song.left += count;
        song.given -= count as u64;
        for frame in self.past.drain(self.past.len() - count..).rev() {
            self.frames.push_front(frame);
        }
    }

    /// Milliseconds of the song that were heard, when `waiting` frames were given away and not heard yet.
    pub fn heard(&self, waiting: u32) -> u32 {
        self.songs.front().map_or(0, |song| {
            let heard = song.given.saturating_sub(waiting.into());
            (heard * 1000 / u64::from(song.rate.max(1))) as u32
        })
    }

    /// How many frames are kept.
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// Nothing of it is wanted any more.
    pub fn clear(&mut self) {
        *self = Tape::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(tape: &mut Tape, most: usize) -> (usize, bool) {
        let mut count = 0;
        let (told, first) = tape.take(most, &mut |_| count += 1);
        assert_eq!(told, count);
        (count, first)
    }

    #[test]
    fn songs_follow_each_other() {
        let mut tape = Tape::default();
        assert_eq!(tape.next(), Next::Over);
        tape.song(1000, false);
        assert_eq!(tape.next(), Next::Late);
        tape.add(&[[0.5; 2]; 300]);
        assert_eq!(tape.room(), 4700);
        assert_eq!(tape.next(), Next::Some(1000));
        assert_eq!(take(&mut tape, 200), (200, true));
        assert_eq!(tape.heard(50), 150);
        tape.song(2000, false);
        tape.add(&[[0.1; 2]; 10]);
        // The first song's end, not mixed with the next one, which has another rate.
        assert_eq!(take(&mut tape, 200), (100, false));
        assert_eq!(tape.next(), Next::Some(2000));
        assert_eq!(take(&mut tape, 200), (10, true));
        assert_eq!(tape.next(), Next::Late);
        tape.whole();
        assert_eq!(tape.next(), Next::Over);
        assert_eq!(tape.heard(0), 5);
        tape.clear();
        assert_eq!((tape.heard(0), tape.len()), (0, 0));
    }

    #[test]
    fn what_was_not_heard_comes_back() {
        let mut tape = Tape::default();
        tape.song(1000, false);
        let frames: Vec<Frame> = (0..600).map(|n| [n as f32; 2]).collect();
        tape.add(&frames);
        take(&mut tape, 500);
        tape.back(100);
        assert_eq!((tape.heard(0), tape.len()), (400, 200));
        let mut heard = Vec::new();
        let (_, first) = tape.take(600, &mut |f| heard.push(f));
        assert!(!first, "it began before");
        assert_eq!(heard, frames[400..]);
        // As much as is still known.
        tape.back(600);
        assert_eq!(tape.heard(0), 350);
    }

    #[test]
    fn a_song_can_be_held() {
        let mut tape = Tape::default();
        tape.song(1000, false);
        tape.add(&[[0.5; 2]; 10]);
        tape.song(1000, true);
        tape.add(&[[0.5; 2]; 20]);
        take(&mut tape, 100);
        assert_eq!((tape.next(), tape.heard(0)), (Next::Over, 10));
        tape.go();
        assert_eq!(tape.next(), Next::Some(1000));
        assert_eq!(take(&mut tape, 100), (20, true));
    }
}
