//! How things get from where they were to where they are to be: all on one spring, with a little life and no wobble. What is
//! asked to go elsewhere on its way turns there without a jolt.

use std::collections::HashMap;
use std::hash::Hash;
use std::time::Instant;

const DAMP: f32 = 0.82;
const SPEED: f32 = 9.5;
/// By then it stands still.
const LONG: f32 = 0.9;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Spring {
    /// How far it was from the end, and how fast, when it began.
    off: f32,
    fast: f32,
    to: f32,
    since: Instant,
}

impl Spring {
    /// Where it is and how fast it goes, so many seconds later.
    fn after(&self, t: f32) -> (f32, f32) {
        if t >= LONG {
            return (self.to, 0.);
        }
        let w = SPEED * (1. - DAMP * DAMP).sqrt();
        let (a, b) = (self.off, (self.fast + DAMP * SPEED * self.off) / w);
        let (sin, cos) = (w * t).sin_cos();
        let fade = (-DAMP * SPEED * t).exp();
        let off = fade * (a * cos + b * sin);
        let fast = fade * (w * (b * cos - a * sin)) - DAMP * SPEED * off;
        (self.to + off, fast)
    }

    fn at(&self, now: Instant) -> (f32, f32) {
        self.after(now.saturating_duration_since(self.since).as_secs_f32())
    }

    fn rests(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.since).as_secs_f32() >= LONG
    }
}

/// All that moves, each by its name.
pub(super) struct Moves<K> {
    all: HashMap<K, Spring>,
    pub now: Instant,
    /// Nothing moves: the person wants it so, or the canvas has only just come.
    pub still: bool,
}

impl<K: Eq + Hash> Moves<K> {
    pub fn new() -> Moves<K> {
        Moves {
            all: HashMap::new(),
            now: Instant::now(),
            still: true,
        }
    }

    /// Where `what` is on its way to `to`. The first time it is there.
    pub fn to(&mut self, what: K, to: f32) -> f32 {
        self.from(what, to, to)
    }

    /// As [`Self::to`], but the first time it begins at `from`.
    pub fn from(&mut self, what: K, from: f32, to: f32) -> f32 {
        if self.still {
            self.all.remove(&what);
            self.all.insert(what, self.rest(to, to));
            return to;
        }
        let (now, new) = (self.now, self.rest(from, to));
        let own = self.all.entry(what).or_insert(new);
        if (own.to - to).abs() > 1e-4 {
            let (at, fast) = own.at(now);
            *own = Spring {
                off: at - to,
                fast,
                to,
                since: now,
            };
        }
        own.at(now).0
    }

    fn rest(&self, from: f32, to: f32) -> Spring {
        Spring {
            off: from - to,
            fast: 0.,
            to,
            since: self.now,
        }
    }

    /// It is there at once, whatever it was.
    pub fn put(&mut self, what: K, at: f32) {
        self.all.insert(what, self.rest(at, at));
    }

    pub fn forget(&mut self, gone: impl Fn(&K) -> bool) {
        self.all.retain(|k, _| !gone(k));
    }

    /// Something is still on its way.
    pub fn go(&self) -> bool {
        let far = |s: &Spring| (s.off.abs() > 1e-4 || s.fast.abs() > 1e-4) && !s.rests(self.now);
        self.all.values().any(far)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn later(moves: &mut Moves<u8>, millis: u64) {
        moves.now += Duration::from_millis(millis);
    }

    #[test]
    fn it_goes_there_and_stays() {
        let mut m = Moves::new();
        m.still = false;
        assert_eq!(m.to(1, 5.), 5., "the first time it is there");
        assert!(!m.go());
        assert_eq!(m.to(1, 105.), 5.);
        let mut last = 5.;
        for _ in 0..6 {
            later(&mut m, 40);
            let at = m.to(1, 105.);
            assert!(at > last && m.go());
            last = at;
        }
        assert!(last > 70.);
        let mut most = last;
        for _ in 0..40 {
            later(&mut m, 16);
            most = most.max(m.to(1, 105.));
        }
        assert!(most < 107.5, "it hardly goes too far: {most}");
        later(&mut m, 400);
        assert_eq!(m.to(1, 105.), 105.);
        assert!(!m.go());
    }

    #[test]
    fn it_turns_without_a_jolt() {
        let mut m = Moves::new();
        m.still = false;
        m.to(1, 0.);
        m.to(1, 100.);
        later(&mut m, 120);
        let before = m.to(1, 100.);
        let turned = m.to(1, 0.);
        assert!((before - turned).abs() < 0.01);
        later(&mut m, 10);
        assert!(m.to(1, 0.) > before, "it still goes on for a moment");
        later(&mut m, 900);
        assert_eq!(m.to(1, 0.), 0.);
    }

    #[test]
    fn what_comes_begins_elsewhere_and_nothing_moves_when_still() {
        let mut m = Moves::new();
        assert_eq!(m.from(1, 0., 1.), 1.);
        m.still = false;
        assert_eq!(m.from(1, 0., 1.), 1.);
        assert_eq!(m.from(2, 0.7, 1.), 0.7);
        m.forget(|k| *k == 2);
        assert!(!m.go());
        m.put(1, 9.);
        assert_eq!(m.to(1, 9.), 9.);
    }
}
