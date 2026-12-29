//! All sounds of the film as one.

use std::sync::Arc;

use crate::board::Place;
use crate::cues::Span;
use crate::sound::{Wave, RATE};

/// How loud the music is while somebody speaks.
const LOW: f32 = 0.22;
/// How long it takes to become so, and to be as loud as before.
const DOWN: f32 = 0.2;
const UP: f32 = 0.45;
/// Between two lines that are nearer to each other it stays quiet.
const PAUSE: f32 = 0.7;
/// How long one that is cut off takes to be gone.
const CUT: f32 = 0.12;
const OUT: f32 = 1.2;
/// One that is not heard from its beginning does not begin with a click.
const IN: f32 = 0.006;

struct Track {
    wave: Arc<Wave>,
    /// What is heard after the first time, for one that begins again.
    ring: Option<Arc<Wave>>,
    from: f32,
    to: f32,
    skip: f32,
    loud: f32,
    /// How long it takes to be gone at the end. One that is over by itself needs none.
    out: f32,
    ducks: bool,
}

#[derive(Default)]
pub struct Mix {
    tracks: Vec<Track>,
    /// When somebody speaks.
    said: Vec<(f32, f32)>,
    /// How long the film is.
    pub whole: f32,
}

fn frame(second: f32) -> usize {
    (second.max(0.) as f64 * RATE as f64).round() as usize
}

impl Mix {
    pub fn new(spans: &[Span], whole: f32) -> Mix {
        let track = |s: &Span| {
            let sound = &s.cue.sound;
            let wave = sound.wave();
            let heard = frame(s.to) - frame(s.from) + frame(s.cue.skip);
            let left = wave.frames().saturating_sub(heard) as f32 / RATE as f32;
            let out = match s.place {
                Place::Music => OUT,
                _ if s.rings && s.to > whole - 0.05 => 1.,
                _ if s.rings || left > 0.03 => CUT,
                // Hardly anything is missing, and that makes no click.
                _ if left > 0. => IN,
                _ => 0.,
            };
            Track {
                wave,
                ring: s.rings.then(|| sound.ring()),
                from: s.from,
                to: s.to,
                skip: s.cue.skip,
                loud: if s.cue.off { 0. } else { s.cue.loud },
                out: out.min(s.to - s.from),
                ducks: s.cue.ducks,
            }
        };
        Mix {
            tracks: spans.iter().map(track).filter(|t| t.loud > 0.).collect(),
            said: said(spans),
            whole,
        }
    }

    /// Nothing is heard in it.
    pub fn is_quiet(&self) -> bool {
        self.tracks.is_empty()
    }

    /// Writes what is heard from this frame on.
    pub fn render(&self, first: usize, to: &mut [[f32; 2]]) {
        to.fill([0.; 2]);
        for track in &self.tracks {
            let (from, end) = (frame(track.from), frame(track.to));
            let skip = frame(track.skip);
            // The end of the first time is in the seam already.
            let ring = track.ring.as_ref();
            let frames = ring.unwrap_or(&track.wave).frames();
            let (out, soft) = (frame(track.out), frame(IN));
            let here = from.max(first)..end.min(first + to.len());
            if frames == 0 {
                continue;
            }
            for at in here {
                let into = at - from;
                let of = into + skip;
                let sample = match ring {
                    _ if of < frames => track.wave.at(of),
                    Some(ring) => ring.at(of % frames),
                    None => break,
                };
                let mut loud = track.loud;
                if end - at < out {
                    loud *= (end - at) as f32 / out as f32;
                }
                if skip > 0 && into < soft {
                    loud *= into as f32 / soft as f32;
                }
                if track.ducks {
                    loud *= ducked(&self.said, at as f32 / RATE as f32);
                }
                let to = &mut to[at - first];
                *to = [to[0] + sample[0] * loud, to[1] + sample[1] * loud];
            }
        }
        to.iter_mut().flatten().for_each(|s| *s = gentle(*s));
    }
}

/// Too much at once is not cut off, but pressed together.
fn gentle(sample: f32) -> f32 {
    const FROM: f32 = 0.8;
    let more = sample.abs() - FROM;
    if more <= 0. {
        return sample;
    }
    let room = 1. - FROM;
    (FROM + room * (more / room).tanh()).copysign(sample)
}

/// When somebody speaks, with the short pauses in between.
pub fn said(spans: &[Span]) -> Vec<(f32, f32)> {
    let lines = spans.iter().filter(|s| matches!(s.place, Place::Line(_)));
    let mut lines: Vec<_> = lines
        .filter(|s| !s.cue.off && s.cue.loud > 0. && !s.cue.sound.is_broken())
        .map(|s| (s.from, s.to))
        .collect();
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut all: Vec<(f32, f32)> = Vec::new();
    for (from, to) in lines {
        match all.last_mut() {
            Some(last) if from - last.1 < PAUSE => last.1 = last.1.max(to),
            _ => all.push((from, to)),
        }
    }
    all
}

/// How much is left of the music at a second.
pub fn ducked(said: &[(f32, f32)], second: f32) -> f32 {
    let next = said.partition_point(|s| s.0 - DOWN <= second);
    let Some((from, to)) = next.checked_sub(1).map(|n| said[n]) else {
        return 1.;
    };
    let part = if second < from {
        (from - second) / DOWN
    } else {
        ((second - to) / UP).clamp(0., 1.)
    };
    LOW + (1. - LOW) * part
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cues::{self, tests::board, tests::sound};
    use crate::film;
    use crate::sound::Cue;

    fn mix(board: &crate::board::Board) -> Mix {
        let takes = film::takes(board, None);
        Mix::new(&cues::spans(board, &takes), film::whole(&takes))
    }

    /// How loud it is around a second.
    fn loud(mix: &Mix, second: f32) -> f32 {
        let mut part = vec![[0.; 2]; RATE as usize / 50];
        mix.render(frame(second), &mut part);
        part.iter().fold(0f32, |top, s| top.max(s[0].abs()))
    }

    fn near(mix: &Mix, second: f32, want: f32) {
        let is = loud(mix, second);
        assert!((is - want).abs() < 0.02, "{second}: {is}, not {want}");
    }

    #[test]
    fn the_music_is_quiet_while_somebody_speaks() {
        let mut board = board();
        board.music = Some(Cue::music(sound("曲", 3.)));
        near(&mix(&board), 3., 0.3);
        // Half a second of quiet instead of a voice, to hear only the music.
        let quiet = crate::sound::Sound::heard("a".into(), &vec![0.; RATE as usize]);
        board.shot_mut(1).line = Some(Cue::line(Arc::new(quiet)));
        let both = mix(&board);
        near(&both, 1.7, 0.3);
        near(&both, 2.5, 0.3 * LOW);
        near(&both, 3.6, 0.3);
        // It goes away with the end of the film.
        near(&both, 6.4, 0.15);
        near(&both, 7., 0.);
        // Nobody asks for it, or what is said is not heard.
        board.shot_mut(1).line.as_mut().unwrap().off = true;
        near(&mix(&board), 2.5, 0.3);
        board.shot_mut(1).line.as_mut().unwrap().off = false;
        board.music.as_mut().unwrap().ducks = false;
        near(&mix(&board), 2.5, 0.3);
        board.music.as_mut().unwrap().off = true;
        board.shot_mut(1).line = None;
        assert!(mix(&board).is_quiet());
    }

    #[test]
    fn one_that_cannot_be_read_does_not_quieten_the_music() {
        use crate::sound::{Sound, Source};
        let mut board = board();
        board.music = Some(Cue::music(sound("曲", 3.)));
        let from = Source::File {
            end: "wav".into(),
            bytes: b"broken".to_vec(),
        };
        let broken = Arc::new(Sound::unread("a".into(), from, 2.));
        broken.read();
        board.shot_mut(1).line = Some(Cue::line(broken));
        near(&mix(&board), 2.5, 0.3);
    }

    #[test]
    fn one_that_begins_again_is_as_it_was_the_first_time() {
        let mut board = board();
        // A knock, and then nothing but a low tone at the end.
        let knock = |n: usize| match n {
            0..2000 => 0.8,
            35000.. => 0.2,
            _ => 0.,
        };
        let samples: Vec<_> = (0..RATE as usize).map(knock).collect();
        let knock = crate::sound::Sound::heard("a".into(), &samples);
        let mut noise = Cue::noise(Arc::new(knock), 0.);
        (noise.long, noise.loud) = (2., 1.);
        board.shot_mut(0).noises = vec![noise];
        let mix = mix(&board);
        let mut all = vec![[0.; 2]; frame(1.9)];
        mix.render(0, &mut all);
        for (n, want) in [(0, 0.8), (1000, 0.8), (3000, 0.), (30000, 0.)] {
            assert!((all[n][0] - want).abs() < 0.01, "{n}: {}", all[n][0]);
        }
        // The second time the end of the first one is still heard, and goes away.
        let again = frame(1.) - (RATE as usize / 4);
        assert!(all[again + 3000][0] > 0.1);
        assert!(all[frame(1.)..frame(1.45)].iter().all(|s| s[0] < 0.3));
    }

    #[test]
    fn what_is_cut_off_does_not_click() {
        let mut board = board();
        let mut noise = Cue::noise(sound("a", 2.), 0.5);
        (noise.long, noise.loud, noise.skip) = (1., 1., 0.25);
        board.shot_mut(0).noises = vec![noise];
        let mix = mix(&board);
        let mut all = vec![[0.; 2]; frame(2.)];
        mix.render(0, &mut all);
        assert!(all[..frame(0.5)].iter().all(|s| s[0] == 0.));
        assert!(all[frame(1.5)..].iter().all(|s| s[0] == 0.));
        // The tone itself goes up by 0.03 from one sample to the next.
        assert!(all.windows(2).all(|s| (s[1][0] - s[0][0]).abs() < 0.035));
        near(&mix, 1., 0.5);
        // It is the same in pieces.
        let mut part = vec![[0.; 2]; 500];
        mix.render(frame(1.2), &mut part);
        assert_eq!(part, all[frame(1.2)..frame(1.2) + 500]);
    }

    #[test]
    fn hardly_shorter_it_ends_without_a_click() {
        let mut board = board();
        let mut cue = Cue::noise(sound("a", 1.02), 0.);
        cue.long = 1.;
        board.shot_mut(0).noises = vec![cue];
        let mut all = vec![[0.; 2]; frame(1.1)];
        mix(&board).render(0, &mut all);
        let end = frame(1.);
        assert!(all[end - 1][0].abs() < 0.01 && all[end] == [0.; 2]);
        // Before that it is as loud as ever.
        let loud = |at: usize| all[at..at + 200].iter().fold(0f32, |l, s| l.max(s[0]));
        assert!(loud(end - 600) > 0.3);
    }

    #[test]
    fn too_much_at_once_is_pressed_together() {
        let mut board = board();
        let noise = |_| Cue {
            loud: 1.,
            ..Cue::noise(sound("a", 1.), 0.)
        };
        board.shot_mut(0).noises = [0; 5].map(noise).to_vec();
        let is = loud(&mix(&board), 0.5);
        assert!(is > 0.95 && is <= 1., "{is}");
        assert_eq!((gentle(0.5), gentle(-0.8)), (0.5, -0.8));
    }
}
