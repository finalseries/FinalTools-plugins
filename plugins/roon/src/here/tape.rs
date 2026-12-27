//! What came of the music and was not heard yet, song after song without a gap.

use std::collections::VecDeque;

/// Left and right, from -1 to 1.
pub type Frame = [f32; 2];
/// As much is kept as is heard in this many seconds: enough for a network that stops for a moment.
const SECONDS: usize = 5;

struct Song {
    rate: u32,
    /// Of what is kept, how much is of this one.
    left: usize,
    /// How much of it was given away to be heard.
    given: u64,
    /// The rest of it will not come any more, or all came.
    whole: bool,
}

#[derive(Default)]
pub struct Tape {
    frames: VecDeque<Frame>,
    /// The first one is what is heard.
    songs: VecDeque<Song>,
}

/// What there is to be heard next.
#[derive(Debug, PartialEq)]
pub enum Next {
    /// Of a song with so many samples a second.
    Some(u32),
    /// It should be there, and is not yet.
    Late,
    /// All was heard.
    Over,
}

impl Tape {
    /// Another song comes after what there is. What is missing of the one before does not come any more.
    pub fn song(&mut self, rate: u32) {
        self.whole();
        self.songs.push_back(Song {
            rate,
            left: 0,
            given: 0,
            whole: false,
        });
    }

    /// The song that comes is all there.
    pub fn whole(&mut self) {
        if let Some(song) = self.songs.back_mut() {
            song.whole = true;
        }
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
            if song.left > 0 {
                return Next::Some(song.rate);
            }
            if !song.whole {
                return Next::Late;
            }
            // The last one stays: how much of it was heard may still be asked.
            if self.songs.len() == 1 {
                return Next::Over;
            }
            self.songs.pop_front();
        }
        Next::Over
    }

    /// Up to so many frames of the one song that [`Self::next`] told, and whether they are its first.
    pub fn take(&mut self, most: usize, on: &mut dyn FnMut(Frame)) -> bool {
        let Some(song) = self.songs.front_mut() else {
            return false;
        };
        let count = most.min(song.left);
        let first = song.given == 0 && count > 0;
        song.left -= count;
        song.given += count as u64;
        self.frames.drain(..count).for_each(on);
        first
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
        let first = tape.take(most, &mut |_| count += 1);
        (count, first)
    }

    #[test]
    fn songs_follow_each_other() {
        let mut tape = Tape::default();
        assert_eq!(tape.next(), Next::Over);
        tape.song(1000);
        assert_eq!(tape.next(), Next::Late);
        tape.add(&[[0.5; 2]; 300]);
        assert_eq!(tape.room(), 4700);
        assert_eq!(tape.next(), Next::Some(1000));
        assert_eq!(take(&mut tape, 200), (200, true));
        assert_eq!(tape.heard(50), 150);
        tape.song(2000);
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
}
