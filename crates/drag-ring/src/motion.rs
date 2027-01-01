//! How it moves: everything that changes is pulled to where it belongs, and slowed.

use crate::shape::{BIG, MIDDLE, SMALL, WORDS};
use crate::MOST;

#[derive(Clone, Copy)]
pub struct Spring {
    now: f32,
    to: f32,
    speed: f32,
    pull: f32,
    slow: f32,
}

impl Spring {
    const fn new(at: f32, pull: f32, slow: f32) -> Spring {
        Spring {
            now: at,
            to: at,
            speed: 0.0,
            pull,
            slow,
        }
    }

    fn step(&mut self, seconds: f32) {
        self.speed += ((self.to - self.now) * self.pull - self.speed * self.slow) * seconds;
        self.now += self.speed * seconds;
    }

    /// A thousandth of the way is not seen.
    fn rests(&self, whole: f32) -> bool {
        (self.to - self.now).abs() < whole / 500.0 && self.speed.abs() < whole / 50.0
    }

    /// From 0 to 1.
    pub fn part(&self) -> f32 {
        self.now.clamp(0.0, 1.0)
    }
}

#[derive(Clone)]
pub struct Motion {
    /// Whether it is there.
    show: Spring,
    size: Spring,
    /// The direction that is chosen, in degrees that may go round more than once, and how far out.
    way: Spring,
    far: Spring,
    /// Whether anything is chosen, and whether each is.
    any: Spring,
    each: [Spring; MOST],
    /// The parts, and what is said after.
    parts: Spring,
    words: Spring,
    done: Spring,
}

/// What is drawn of it.
pub struct Now {
    pub show: f32,
    pub size: f32,
    pub way: f32,
    /// From the middle to the words.
    pub far: f32,
    pub any: f32,
    pub each: [f32; MOST],
    pub parts: f32,
    pub words: f32,
    pub done: f32,
}

impl Motion {
    pub fn opens() -> Motion {
        let mut show = Spring::new(0.0, 520.0, 42.0);
        show.to = 1.0;
        Motion {
            show,
            size: Spring::new(BIG, 300.0, 31.0),
            way: Spring::new(0.0, 330.0, 30.0),
            far: Spring::new(0.0, 420.0, 29.0),
            any: Spring::new(0.0, 700.0, 52.0),
            each: [Spring::new(0.0, 700.0, 52.0); MOST],
            parts: Spring::new(1.0, 1100.0, 66.0),
            words: Spring::new(0.0, 420.0, 40.0),
            done: Spring::new(0.0, 120.0, 22.0),
        }
    }

    /// As small as after something was chosen.
    pub fn opens_small() -> Motion {
        let mut all = Motion::opens();
        all.drops();
        (all.size.now, all.parts.now, all.words.now) = (SMALL, 0.0, 1.0);
        all
    }

    /// As when it has been there for a while with this chosen.
    pub fn opened(part: Option<(usize, u16)>) -> Motion {
        let mut all = Motion::opens();
        all.chooses(part);
        for spring in [&mut all.show, &mut all.far, &mut all.any] {
            spring.now = spring.to;
        }
        for spring in &mut all.each {
            spring.now = spring.to;
        }
        all
    }

    pub fn chooses(&mut self, part: Option<(usize, u16)>) {
        let is_new = self.any.to == 0.0;
        for (n, each) in self.each.iter_mut().enumerate() {
            each.to = f32::from(part.is_some_and(|p| p.0 == n));
        }
        self.any.to = f32::from(part.is_some());
        self.far.to = if part.is_some() { WORDS } else { 0.0 };
        let Some((_, way)) = part else {
            return;
        };
        let way = f32::from(way);
        if is_new && self.far.now < MIDDLE {
            // It comes from the middle, not from where it was last.
            (self.way.now, self.way.to, self.way.speed) = (way, way, 0.0);
        } else {
            // The short way round.
            self.way.to += (way - self.way.to + 540.0).rem_euclid(360.0) - 180.0;
        }
    }

    pub fn drops(&mut self) {
        self.size.to = SMALL;
        self.parts.to = 0.0;
        self.words.to = 1.0;
    }

    pub fn done(&mut self, part: f32) {
        self.done.to = part.clamp(0.0, 1.0);
    }

    pub fn comes(&mut self) {
        self.show.to = 1.0;
    }

    pub fn goes(&mut self) {
        self.show.to = 0.0;
    }

    pub fn is_gone(&self) -> bool {
        self.show.to == 0.0 && self.show.now < 0.02
    }

    /// Whether another picture of it would be the same.
    pub fn rests(&self) -> bool {
        let parts = [&self.show, &self.any, &self.parts, &self.words, &self.done];
        parts.into_iter().chain(&self.each).all(|s| s.rests(1.0))
            && self.size.rests(BIG)
            && self.far.rests(WORDS)
            && self.way.rests(360.0)
    }

    pub fn step(&mut self, seconds: f32) {
        // After a pause it goes on from where it was.
        const STEPS: u8 = 4;
        let part = seconds.min(0.034) / f32::from(STEPS);
        for _ in 0..STEPS {
            for spring in [
                &mut self.show,
                &mut self.size,
                &mut self.way,
                &mut self.far,
                &mut self.any,
                &mut self.parts,
                &mut self.words,
                &mut self.done,
            ] {
                spring.step(part);
            }
            for each in &mut self.each {
                each.step(part);
            }
        }
    }

    pub fn now(&self) -> Now {
        Now {
            show: self.show.part(),
            size: self.size.now.max(1.0),
            way: self.way.now,
            far: (self.far.now / WORDS).clamp(0.0, 1.0),
            any: self.any.part(),
            each: self.each.map(|e| e.part()),
            parts: self.parts.part(),
            words: self.words.part(),
            done: self.done.part(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(motion: &mut Motion, seconds: f32) {
        for _ in 0..(seconds * 60.0) as u32 {
            motion.step(1.0 / 60.0);
        }
    }

    #[test]
    fn it_opens_and_rests() {
        let mut motion = Motion::opens();
        assert!(!motion.rests());
        wait(&mut motion, 0.6);
        assert!(motion.rests());
        assert!(motion.now().show > 0.99);
        motion.goes();
        wait(&mut motion, 0.6);
        assert!(motion.is_gone());
    }

    #[test]
    fn it_turns_the_short_way() {
        let mut motion = Motion::opens();
        motion.chooses(Some((3, 270)));
        assert_eq!(motion.now().way, 270.0);
        wait(&mut motion, 0.6);
        motion.chooses(Some((0, 0)));
        for _ in 0..60 {
            motion.step(1.0 / 60.0);
            assert!(motion.now().way > 269.0);
        }
        assert!((motion.now().way - 360.0).abs() < 1.0);
        assert!(motion.now().each[0] > 0.99 && motion.now().each[3] < 0.01);
        motion.chooses(None);
        wait(&mut motion, 0.6);
        assert!(motion.now().far < 0.01 && motion.rests());
    }

    #[test]
    fn it_ends_small() {
        let mut motion = Motion::opens();
        wait(&mut motion, 0.6);
        motion.drops();
        motion.done(1.0);
        wait(&mut motion, 1.0);
        let now = motion.now();
        assert!((now.size - SMALL).abs() < 0.5 && now.parts < 0.01 && now.done > 0.99);
        let mut there = Motion::opened(Some((2, 180)));
        assert!(there.rests() && there.now().each[2] == 1.0 && there.now().way == 180.0);
        there.drops();
        wait(&mut there, 1.0);
        assert!((there.now().size - SMALL).abs() < 0.5 && there.now().words > 0.99);
        assert!((Motion::opens_small().now().size - SMALL).abs() < 0.01);
    }
}
