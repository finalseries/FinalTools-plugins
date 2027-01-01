//! What the dial and the texts around it show, and how it gets there: the needle does not jump to a new speed, it moves.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use crate::line::Card;
use crate::measure::Stage;
use crate::paint::Painter;

/// Between two pictures while something moves.
const FRAME: Duration = Duration::from_millis(40);
/// The time in which the needle does about two thirds of its way.
const EASE: f32 = 0.16;
/// So little is not seen any more, in parts of the whole scale.
const STILL: f32 = 0.0015;
/// How long the needle goes once over the scale and back when a test begins.
const SWEEP: Duration = Duration::from_millis(900);
/// How fast the lights go while there is no speed yet, and how much faster at the end of the scale, in whole ways a
/// second.
const SLOW: f32 = 0.1;
const FASTER: f32 = 1.5;
/// How far it trembles at the end of the scale.
const SHAKE: f32 = 0.006;

/// The marks of the scale, the same way apart: a slow line and a fast one can both be read. The middle one is at the top.
pub type Scale = [f64; 7];
const USUAL: Scale = [0.0, 10.0, 50.0, 100.0, 250.0, 500.0, 1000.0];
const FAST: Scale = [0.0, 100.0, 500.0, 1000.0, 2500.0, 5000.0, 10000.0];

/// What the picture is of.
#[derive(Clone, Debug, PartialEq)]
pub enum Seen {
    Dial(Shown),
    Line(Card),
}

/// What is known, in megabits a second and milliseconds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub down: Option<f64>,
    pub up: Option<f64>,
    /// Of the time before, so paler than what is measured now.
    pub before: bool,
    /// What the test that runs is at, and how much of that is done.
    pub runs: Option<(Stage, f32)>,
    /// In the opening of the dial while no test runs: what went wrong, and what can be done.
    pub title: String,
    pub hint: String,
    pub latency: Option<f64>,
    pub jitter: Option<f64>,
    /// Below on the left: the latency while the line is busy, or what a test costs.
    pub note: String,
    /// The line can be checked: nothing runs.
    pub can_check: bool,
    /// There are results before to be seen. Never without the one above.
    pub can_past: bool,
    pub server: String,
    /// Counts the tests: another number is another test, which begins with a sweep.
    pub test: u32,
}

impl Shown {
    /// The speed the needle is for. At rest there is none.
    pub fn now(&self) -> Option<f64> {
        match self.runs?.0 {
            Stage::Down => self.down,
            Stage::Up => self.up,
            _ => None,
        }
    }

    /// The same all the time that a test is seen, unless the line turns out to be a very fast one.
    fn scale(&self) -> &'static Scale {
        let fast = [self.down, self.up]
            .into_iter()
            .flatten()
            .any(|s| s > 1000.0);
        if fast {
            &FAST
        } else {
            &USUAL
        }
    }
}

/// Where `mbps` is on `scale`, from 0 to 1.
pub fn part(scale: &[f64], mbps: f64) -> f32 {
    let steps = (scale.len() - 1) as f64;
    let Some(over) = scale.iter().position(|mark| *mark > mbps) else {
        return 1.0;
    };
    let Some(under) = over.checked_sub(1) else {
        return 0.0;
    };
    let within = (mbps - scale[under]) / (scale[over] - scale[under]);
    ((under as f64 + within) / steps) as f32
}

/// One picture: what is written, and where the needle is, from 0 to 1.
#[derive(Clone, Debug)]
pub struct Face {
    pub shown: Shown,
    pub scale: &'static Scale,
    pub needle: f32,
    /// So much the needle is beside its place: it trembles, as over an engine.
    pub shake: f32,
    /// How far the lights on the road went, since the panel opened.
    pub road: f32,
}

/// The needle on its way.
struct Dial {
    face: Face,
    sweep: Option<Instant>,
    began: Instant,
}

impl Dial {
    fn new(shown: Shown) -> Dial {
        let mut dial = Dial {
            face: Face {
                scale: shown.scale(),
                shown,
                needle: 0.0,
                shake: 0.0,
                road: 0.0,
            },
            sweep: None,
            began: Instant::now(),
        };
        // Opened, it stands where it is to be.
        dial.step(f32::INFINITY);
        dial
    }

    fn show(&mut self, shown: Shown) {
        if shown.test != self.face.shown.test {
            self.sweep = Some(Instant::now());
        }
        self.face.scale = shown.scale();
        self.face.shown = shown;
    }

    /// `seconds` later. Whether anything still moves.
    fn step(&mut self, seconds: f32) -> bool {
        let swept = self
            .sweep
            .map(|began| began.elapsed().as_secs_f32() / SWEEP.as_secs_f32());
        let time = self.began.elapsed().as_secs_f32();
        let face = &mut self.face;
        face.shake = 0.0;
        if seconds.is_finite() {
            face.road += seconds * (SLOW + FASTER * face.needle);
        }
        if let Some(s) = swept.filter(|s| *s < 1.0) {
            // Up and down again, slowly at the ends.
            face.needle = (1.0 - (s * std::f32::consts::TAU).cos()) / 2.0;
            return true;
        }
        self.sweep = None;
        let near = 1.0 - (-seconds / EASE).exp();
        let to = face.shown.now().map_or(0.0, |mbps| part(face.scale, mbps));
        if (to - face.needle).abs() <= STILL {
            face.needle = to;
        } else {
            face.needle += (to - face.needle) * near;
        }
        if face.shown.now().is_some() {
            face.shake = SHAKE * face.needle * ((time * 41.0).sin() + (time * 67.0).sin()) / 2.0;
            return true;
        }
        face.needle != to
    }
}

/// Draws what comes from `seen` and hands each picture to `take`, until that says no more or nobody sends any more. An
/// error when Windows cannot draw. While nothing moves it waits.
pub fn work(
    seen: &Receiver<Seen>,
    mut take: impl FnMut(&[u8]) -> bool,
) -> windows::core::Result<()> {
    let painter = Painter::new()?;
    let Ok(first) = seen.recv() else {
        return Ok(());
    };
    // It is kept while a card is shown.
    let mut dial: Option<Dial> = None;
    let show = |dial: &mut Option<Dial>, seen| match (seen, dial) {
        (Seen::Line(line), _) => Some(line),
        (Seen::Dial(shown), Some(dial)) => {
            dial.show(shown);
            None
        }
        (Seen::Dial(shown), dial) => {
            *dial = Some(Dial::new(shown));
            None
        }
    };
    let mut card = show(&mut dial, first);
    let began = Instant::now();
    let mut last = Instant::now();
    let mut moves = false;
    loop {
        let png = match (&card, &dial) {
            (Some(card), _) => painter.card(card, began.elapsed().as_secs_f32())?,
            (None, Some(dial)) => painter.png(&dial.face)?,
            (None, None) => return Ok(()),
        };
        if !take(&png) {
            return Ok(());
        }
        let next = if moves {
            seen.recv_timeout(FRAME.saturating_sub(last.elapsed()))
        } else {
            let next = seen.recv().map_err(|_| RecvTimeoutError::Disconnected);
            // It stood still until now.
            last = Instant::now();
            next
        };
        match next {
            Ok(newer) => {
                card = show(&mut dial, seen.try_iter().last().unwrap_or(newer));
                // Its time is not over yet.
                if moves && last.elapsed() < FRAME {
                    std::thread::sleep(FRAME.saturating_sub(last.elapsed()));
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
        let since = last.elapsed();
        last = Instant::now();
        moves = match (&card, &mut dial) {
            (Some(card), _) => card.moves,
            (None, Some(dial)) => dial.step(since.as_secs_f32()),
            (None, None) => false,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn at(stage: Stage) -> Shown {
        Shown {
            down: Some(244.0),
            up: Some(367.0),
            runs: Some((stage, 0.5)),
            ..Shown::default()
        }
    }

    #[test]
    fn a_speed_has_its_place_on_the_scale() {
        for (n, mark) in USUAL.iter().enumerate() {
            assert!((part(&USUAL, *mark) - n as f32 / 6.0).abs() < 1e-6);
        }
        assert!((part(&USUAL, 75.0) - 2.5 / 6.0).abs() < 1e-6);
        assert_eq!((part(&USUAL, 5000.0), part(&USUAL, -1.0)), (1.0, 0.0));
        let fast = Shown {
            up: Some(1200.0),
            ..at(Stage::Up)
        };
        assert_eq!((fast.scale(), at(Stage::Up).scale()), (&FAST, &USUAL));
    }

    #[test]
    fn the_needle_moves_to_its_place_and_stands() {
        let mut dial = Dial::new(at(Stage::Down));
        assert_eq!(dial.face.needle, part(&USUAL, 244.0));
        // It lives, and stays where it is.
        assert!(dial.step(0.1) && dial.face.shake.abs() <= SHAKE);
        assert_eq!(dial.face.needle, part(&USUAL, 244.0));
        dial.show(at(Stage::Up));
        let to = part(&USUAL, 367.0);
        let mut before = dial.face.needle;
        let mut steps = 0;
        while dial.step(FRAME.as_secs_f32()) && dial.face.needle != to {
            assert!(dial.face.needle > before && dial.face.needle < to);
            before = dial.face.needle;
            steps += 1;
        }
        assert!((3..40).contains(&steps), "{steps}");
        // At rest it goes back.
        dial.show(Shown {
            runs: None,
            ..at(Stage::Up)
        });
        dial.step(f32::INFINITY);
        assert!(!dial.step(0.1));
        assert_eq!(dial.face.needle, 0.0);
        // The lights went on, and stand too.
        let road = dial.face.road;
        assert!(road > 0.0);
        // Another test sweeps first.
        dial.show(Shown {
            test: 1,
            ..Shown::default()
        });
        assert!(dial.step(0.066) && dial.sweep.is_some());
        dial.sweep = Some(Instant::now() - SWEEP);
        dial.step(f32::INFINITY);
        assert_eq!((dial.sweep, dial.step(0.1)), (None, false));
    }

    #[test]
    fn it_draws_while_something_moves_and_ends_with_the_panel() {
        let (send, shown) = channel();
        send.send(Seen::Dial(Shown::default())).unwrap();
        let (tell, pictures) = channel();
        let thread = std::thread::spawn(move || {
            work(&shown, |png| {
                assert!(png.starts_with(b"\x89PNG"));
                tell.send(png.len()).is_ok()
            })
        });
        let long = Duration::from_secs(10);
        pictures.recv_timeout(long).unwrap();
        // Nothing moves.
        assert!(pictures.recv_timeout(Duration::from_millis(300)).is_err());
        send.send(Seen::Dial(at(Stage::Down))).unwrap();
        for _ in 0..5 {
            assert!(pictures.recv_timeout(long).unwrap() > 1000);
        }
        drop(send);
        thread.join().unwrap().unwrap();
    }
}
