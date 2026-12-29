//! Where the sounds of a board lie in its film.

use crate::board::{Board, Place};
use crate::film::{self, Take};
use crate::sound::{Cue, Till};

/// No more rows of noises than this are seen, one over the other.
pub const ROWS: usize = 4;
/// Something that is heard is at least this long.
pub const LEAST: f32 = 0.1;

/// A sound, from when to when it is heard, in seconds of the film.
#[derive(Clone, Debug)]
pub struct Span {
    pub place: Place,
    pub cue: Cue,
    pub from: f32,
    pub to: f32,
    /// It is heard for longer than it is, so it begins again.
    pub rings: bool,
    /// Which row it is in, for one of the noises.
    pub row: usize,
    /// How many others are in that row at the same time.
    pub more: usize,
}

impl Span {
    /// Which second of the sound is heard then.
    pub fn within(&self, second: f32) -> f32 {
        second - self.from + self.cue.skip
    }
}

/// The shot in which a second is, and how much of it is over by then.
pub fn shot_at(takes: &[Take], second: f32) -> Option<(usize, f32)> {
    let (take, _) = film::at(takes, second + 0.001)?;
    let long = take.long as f32 / 10.;
    let into = second - take.from as f32 / 10.;
    Some((take.shot, into.clamp(0., long)))
}

/// When something begins that is in a shot of so many seconds: while the shot is there, however short that has become.
pub fn begins(at: f32, long: f32) -> f32 {
    at.clamp(0., long - LEAST)
}

/// When the shot is over with which something ends that begins then. None if that shot is gone, or over before.
pub fn shot_ends(board: &Board, takes: &[Take], id: u32, from: f32) -> Option<f32> {
    let of = takes.iter().find(|t| board.shot(t.shot).id == id)?;
    let to = (of.from + of.long) as f32 / 10.;
    (to > from + LEAST - 0.01).then_some(to)
}

/// When it is over.
fn until(board: &Board, takes: &[Take], cue: &Cue, from: f32, whole: f32) -> f32 {
    let to = match cue.till {
        Till::End => whole,
        Till::Long => from + cue.long,
        Till::Shot(id) => shot_ends(board, takes, id, from).unwrap_or(from + cue.long),
    };
    to.min(whole)
}

/// All sounds of the board: what is said, then the noises in the order they begin, then the music.
pub fn spans(board: &Board, takes: &[Take]) -> Vec<Span> {
    let whole = film::whole(takes);
    let mut lines = Vec::new();
    let mut noises = Vec::new();
    let span = |place, cue: &Cue, from: f32, to: f32| Span {
        place,
        from,
        to,
        rings: !matches!(place, Place::Line(_))
            && to - from + cue.skip > cue.sound.seconds() + 0.06,
        row: 0,
        more: 0,
        cue: cue.clone(),
    };
    for take in takes {
        let shot = board.shot(take.shot);
        let long = take.long as f32 / 10.;
        let first = take.from as f32 / 10.;
        if let Some(cue) = &shot.line {
            let from = first + begins(cue.at, long);
            let to = (from + cue.sound.seconds()).min(whole);
            lines.push(span(Place::Line(take.shot), cue, from, to));
        }
        for (n, cue) in shot.noises.iter().enumerate() {
            let from = first + begins(cue.at, long);
            let to = until(board, takes, cue, from, whole);
            noises.push(span(Place::Noise(take.shot, n), cue, from, to));
        }
    }
    noises.sort_by(|a, b| a.from.total_cmp(&b.from));
    let mut ends: Vec<f32> = Vec::new();
    for noise in &mut noises {
        let free = ends.iter().position(|end| *end <= noise.from + 0.02);
        noise.row = free.unwrap_or(ends.len()).min(ROWS - 1);
        match ends.get_mut(noise.row) {
            Some(end) => *end = end.max(noise.to),
            None => ends.push(noise.to),
        }
    }
    // Only in the last row there may be more than one at a time.
    for n in 0..noises.len() {
        if noises[n].row < ROWS - 1 {
            continue;
        }
        let to = noises[n].to - 0.02;
        for other in n + 1..noises.len() {
            if noises[other].from >= to {
                break;
            }
            if noises[other].row == ROWS - 1 {
                noises[n].more += 1;
                noises[other].more += 1;
            }
        }
    }
    lines.extend(noises);
    if let Some(cue) = board.music.as_ref().filter(|_| whole > 0.) {
        let from = cue.at.clamp(0., whole - LEAST);
        let to = until(board, takes, cue, from, whole);
        lines.push(span(Place::Music, cue, from, to));
    }
    lines
}

/// How many rows the noises have.
pub fn rows(spans: &[Span]) -> usize {
    let noises = spans.iter().filter(|s| matches!(s.place, Place::Noise(..)));
    noises.map(|s| s.row + 1).max().unwrap_or(0)
}

/// By how many seconds what is said is longer than its shot.
pub fn over(board: &Board, shot: usize) -> Option<f32> {
    let s = board.shot(shot);
    let cue = s.line.as_ref()?;
    let long = film::long(s) as f32 / 10.;
    let more = begins(cue.at, long) + cue.sound.seconds() - long;
    (more > 0.06).then_some(more)
}

/// So long, in tenths of a second, a shot has to be for something that ends then: in halves of a second. Nothing of it is cut
/// off, but for what comes from counting.
pub fn need(seconds: f32) -> u32 {
    ((((seconds - 0.001) * 2.).ceil() * 5.) as u32).clamp(5, crate::board::LONGEST)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::board::{Dot, Mark, Slot};
    use crate::sound::{Sound, RATE};
    use std::sync::Arc;

    /// Without a file it is as good as one with.
    pub fn sound(name: &str, seconds: f32) -> Arc<Sound> {
        let count = (seconds * RATE as f32).round() as usize;
        let samples: Vec<_> = (0..count).map(|n| (n as f32 * 0.06).sin() * 0.5).collect();
        Arc::new(Sound::heard(name.into(), &samples))
    }

    /// Three shots of 2, 3 and 2 seconds.
    pub fn board() -> Board {
        let mut board = Board::default();
        for (shot, time) in [0, 30, 20].into_iter().enumerate() {
            let slot = Slot { shot, last: false };
            let mark = Mark::Subject(vec![Dot::default()]);
            board.picture_mut(slot).marks.push(Arc::new(mark));
            board.shot_mut(shot).time = time;
        }
        board
    }

    fn all(board: &Board) -> Vec<(Place, f32, f32, bool, usize)> {
        let short = |s: f32| (s * 100.).round() / 100.;
        let spans = spans(board, &film::takes(board, None));
        let of = |s: &Span| (s.place, short(s.from), short(s.to), s.rings, s.row);
        spans.iter().map(of).collect()
    }

    #[test]
    fn each_sound_lies_where_its_shot_is() {
        let mut board = board();
        board.shot_mut(1).line = Some(Cue::line(sound("a", 4.)));
        let door = Cue::noise(sound("门", 0.5), 1.);
        board.shot_mut(0).noises = vec![door.clone()];
        board.music = Some(Cue::music(sound("曲", 3.)));
        let want = [
            (Place::Line(1), 2., 6., false, 0),
            (Place::Noise(0, 0), 1., 1.5, false, 0),
            (Place::Music, 0., 7., true, 0),
        ];
        assert_eq!(all(&board), want);
        assert_eq!((over(&board, 1), over(&board, 0)), (Some(1.), None));
        assert_eq!(
            (need(4.), need(4.04), need(4.2), need(0.1)),
            (40, 45, 45, 5)
        );
        // The shot is shorter now, and the noise still in it. What is said ends with the film.
        board.shot_mut(0).time = 5;
        board.shot_mut(2).time = 5;
        assert_eq!(all(&board)[0], (Place::Line(1), 0.5, 4., false, 0));
        assert_eq!(all(&board)[1], (Place::Noise(0, 0), 0.4, 0.9, false, 0));
        // Without a shot there is no film, and nothing in it.
        let none = Board {
            music: board.music.clone(),
            ..Default::default()
        };
        assert!(all(&none).is_empty());
    }

    #[test]
    fn a_noise_in_a_shot_that_became_short_still_ends_with_it() {
        let mut board = board();
        let id = board.id(0);
        let mut rain = Cue::noise(sound("雨", 1.), 1.);
        rain.till = Till::Shot(id);
        board.shot_mut(0).noises = vec![rain];
        board.shot_mut(0).time = 5;
        assert_eq!(all(&board)[0], (Place::Noise(0, 0), 0.4, 0.5, false, 0));
        // The one it ended with is gone, and no other is taken for it.
        board.remove(0);
        let mut rain = Cue::noise(sound("雨", 1.), 1.);
        rain.till = Till::Shot(id);
        board.shot_mut(0).noises = vec![rain];
        assert_ne!(board.id(1), id);
        // Nor when only somebody who waits for a file knows it.
        let last = board.id(2);
        board.remove(2);
        assert_ne!(board.id(2), last);
    }

    #[test]
    fn a_noise_ends_with_a_shot() {
        let mut board = board();
        let id = board.id(1);
        assert!(id != 0 && board.id(1) == id && board.id(2) != id);
        let mut rain = Cue::noise(sound("雨", 1.), 0.5);
        rain.till = Till::Shot(id);
        board.shot_mut(0).noises = vec![rain.clone()];
        assert_eq!(all(&board)[0], (Place::Noise(0, 0), 0.5, 5., true, 0));
        board.shot_mut(1).time = 60;
        assert_eq!(all(&board)[0].2, 8.);
        // The shot goes before it, or is gone: it is as long as it was.
        board.carry(1, 0);
        assert_eq!(all(&board)[0].1, 6.5);
        assert_eq!(all(&board)[0].2, 7.5);
        board.remove(0);
        assert_eq!(all(&board)[0].2, 1.5);
        rain.till = Till::End;
        board.shot_mut(0).noises = vec![rain];
        assert_eq!(all(&board)[0].2, 4.);
    }

    #[test]
    fn noises_at_the_same_time_are_in_rows() {
        let mut board = board();
        let at = |at: f32| Cue::noise(sound("a", 1.), at);
        board.shot_mut(0).noises = [1., 0., 0.5, 0.6, 0.7, 0.8].map(at).to_vec();
        let rows: Vec<_> = all(&board).iter().map(|s| (s.1, s.4)).collect();
        assert_eq!(
            rows,
            [(0., 0), (0.5, 1), (0.6, 2), (0.7, 3), (0.8, 3), (1., 0)]
        );
        assert_eq!(super::rows(&spans(&board, &film::takes(&board, None))), 4);
    }

    #[test]
    fn a_second_is_in_a_shot() {
        let takes = film::takes(&board(), None);
        let near = |s, want: (usize, f32)| {
            let (shot, into) = shot_at(&takes, s).unwrap();
            assert!(
                shot == want.0 && (into - want.1).abs() < 0.001,
                "{s}: {shot} {into}"
            );
        };
        near(0., (0, 0.));
        near(1.5, (0, 1.5));
        near(2., (1, 0.));
        near(6.9, (2, 1.9));
        assert!(shot_at(&[], 0.).is_none());
    }
}
