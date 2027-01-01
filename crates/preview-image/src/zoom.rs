//! How large a picture is seen and which part of it: numbers only. All are dots of the screen, from the upper left corner of
//! where the content is; a scale of 1 is a dot of the picture for a dot of the screen.

/// One press of a key or a button, or one notch of the wheel.
const STEP: f64 = 1.25;
const MOST: f64 = 16.0;
/// An arrow key goes so much of what is seen.
const PART: f64 = 1.0 / 8.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zoom {
    /// Of the picture, the right way up.
    size: (f64, f64),
    room: (f64, f64),
    scale: f64,
    /// Where the corner of the picture is.
    at: (f64, f64),
    /// It is as large as fits, and stays so whatever becomes of the window.
    fits: bool,
}

impl Zoom {
    pub fn new(size: (u32, u32)) -> Zoom {
        let mut zoom = Zoom {
            size: (size.0.into(), size.1.into()),
            room: (1.0, 1.0),
            scale: 1.0,
            at: (0.0, 0.0),
            fits: true,
        };
        zoom.fit();
        zoom
    }

    pub fn scale(&self) -> f64 {
        self.scale
    }

    /// The same picture and window dimensions, possibly at a different corner.
    pub fn same_size(&self, other: Zoom) -> bool {
        self.size == other.size && self.room == other.room && self.scale == other.scale
    }

    /// The least there is: all of it is seen. One that is smaller than the window is not made larger for that.
    fn least(&self) -> f64 {
        let by = (self.room.0 / self.size.0).min(self.room.1 / self.size.1);
        by.min(1.0)
    }

    /// How large the whole of it is seen.
    pub fn whole(&self) -> (u32, u32) {
        let side = |n: f64| (n * self.scale).round().max(1.0) as u32;
        (side(self.size.0), side(self.size.1))
    }

    /// Where its corner is.
    pub fn corner(&self) -> (i32, i32) {
        (self.at.0.round() as i32, self.at.1.round() as i32)
    }

    /// What is seen, in a room of this size from now on.
    pub fn set_room(&mut self, room: (u32, u32)) {
        let room = (f64::from(room.0.max(1)), f64::from(room.1.max(1)));
        if room == self.room {
            return;
        }
        let middle = self.under((self.room.0 / 2.0, self.room.1 / 2.0));
        self.room = room;
        let least = self.least();
        if self.fits || self.scale < least {
            return self.fit();
        }
        self.put(middle, (room.0 / 2.0, room.1 / 2.0));
    }

    pub fn fit(&mut self) {
        (self.scale, self.fits) = (self.least(), true);
        self.settle();
    }

    /// Which dot of the picture is there.
    fn under(&self, at: (f64, f64)) -> (f64, f64) {
        (
            (at.0 - self.at.0) / self.scale,
            (at.1 - self.at.1) / self.scale,
        )
    }

    /// Has that dot of the picture be there, as far as nothing beside it is seen.
    fn put(&mut self, dot: (f64, f64), at: (f64, f64)) {
        self.at = (at.0 - dot.0 * self.scale, at.1 - dot.1 * self.scale);
        self.settle();
    }

    fn settle(&mut self) {
        let whole = self.whole();
        let side = |at: f64, whole: u32, room: f64| {
            let over = room - f64::from(whole);
            if over >= 0.0 {
                (over / 2.0).floor()
            } else {
                at.clamp(over, 0.0)
            }
        };
        self.at = (
            side(self.at.0, whole.0, self.room.0),
            side(self.at.1, whole.1, self.room.1),
        );
    }

    fn middle(&self) -> (f64, f64) {
        (self.room.0 / 2.0, self.room.1 / 2.0)
    }

    /// Larger by so many steps, or smaller if it is less than 0, around what is `at` there or in the middle. False if that is
    /// no other size.
    pub fn step(&mut self, steps: f64, at: Option<(f64, f64)>) -> bool {
        let mut scale = self.scale;
        let mut left = steps.abs();
        while left > 0.0 {
            let by = STEP.powf(left.min(1.0) * steps.signum());
            let next = scale * by;
            // Never past 100 % without a stop there.
            let passes = (scale - 1.0) * (next - 1.0) < 0.0 && (scale - 1.0).abs() > 1e-6;
            scale = if passes || (next - 1.0).abs() < 1e-6 {
                1.0
            } else {
                next
            };
            left -= 1.0;
        }
        self.set(scale, at)
    }

    /// So many times as large, as two fingers have it.
    pub fn by(&mut self, times: f64, at: (f64, f64)) -> bool {
        self.set(self.scale * times, Some(at))
    }

    pub fn set(&mut self, scale: f64, at: Option<(f64, f64)>) -> bool {
        let least = self.least();
        let scale = if scale.is_finite() { scale } else { least };
        let scale = scale.clamp(least, MOST);
        let (was, fitted) = (self.scale, self.fits);
        let at = at.unwrap_or(self.middle());
        let dot = self.under(at);
        self.scale = scale;
        // One that is as large as fits because it is no larger stays so if it is made larger later.
        self.fits = scale <= least;
        self.put(dot, at);
        was != scale || fitted != self.fits
    }

    /// Two clicks: as large as it is around what is there, and all of it again the next time.
    pub fn turn(&mut self, at: (f64, f64)) -> bool {
        if !self.fits {
            self.fit();
            return true;
        }
        if self.scale == 1.0 {
            return false;
        }
        let dot = self.under(at);
        (self.scale, self.fits) = (1.0, false);
        self.put(dot, self.middle());
        true
    }

    /// Has it follow the mouse. False if there is nowhere to go.
    pub fn drag(&mut self, by: (f64, f64)) -> bool {
        let was = self.at;
        self.at = (was.0 + by.0, was.1 + by.1);
        self.settle();
        was != self.at
    }

    /// Goes towards there by an eighth of what is seen.
    pub fn go(&mut self, x: i32, y: i32) -> bool {
        let by = |n: i32, room: f64| -f64::from(n) * (room * PART).round().max(1.0);
        self.drag((by(x, self.room.0), by(y, self.room.1)))
    }

    /// As it is written: 12.5 is 12.5 %.
    pub fn percent(&self) -> String {
        let percent = self.scale * 100.0;
        if percent >= 10.0 {
            let whole = percent.round() as u32;
            return if whole < 1_000 {
                format!("{whole}%")
            } else {
                format!("{},{:03}%", whole / 1_000, whole % 1_000)
            };
        }
        let short = format!("{percent:.2}");
        let short = short.trim_end_matches('0').trim_end_matches('.');
        if short == "0" {
            "<0.01%".into()
        } else {
            format!("{short}%")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_the_beginning_it_is_as_large_as_fits() {
        let mut zoom = Zoom::new((6_000, 4_000));
        zoom.set_room((1, 1));
        assert_eq!((zoom.fits, zoom.whole()), (true, (1, 1)));
    }

    fn zoom(size: (u32, u32), room: (u32, u32)) -> Zoom {
        let mut zoom = Zoom::new(size);
        zoom.set_room(room);
        zoom
    }

    #[test]
    fn it_begins_with_all_of_it_and_never_larger_than_it_is() {
        let large = zoom((6_000, 4_000), (1_200, 900));
        assert_eq!((large.scale(), large.whole()), (0.2, (1_200, 800)));
        assert_eq!(large.corner(), (0, 50));
        let small = zoom((64, 64), (1_200, 900));
        assert_eq!((small.scale(), small.corner()), (1.0, (568, 418)));
        // At least one dot of it, however thin.
        assert_eq!(zoom((1, 16_384), (1_000, 500)).whole(), (1, 500));
        assert_eq!(zoom((1, 1), (1_000, 500)).whole(), (1, 1));
    }

    #[test]
    fn every_step_is_as_large_but_for_the_stops() {
        let mut zoom = zoom((6_000, 4_000), (1_200, 900));
        let (mut seen, mut last) = (vec![], 0.2);
        while zoom.step(1.0, None) {
            let scale = zoom.scale();
            let times = scale / last;
            let stops = scale == 1.0 || scale == MOST;
            assert!(
                (times - STEP).abs() < 1e-9 || stops && times < STEP,
                "{scale}"
            );
            seen.push(scale);
            last = scale;
        }
        assert!(seen.contains(&1.0));
        assert_eq!(last, 16.0);
        while zoom.step(-1.0, None) {
            let times = last / zoom.scale();
            let stops = zoom.scale() == 1.0 || zoom.scale() == 0.2;
            assert!((times - STEP).abs() < 1e-9 || stops && times < STEP);
            last = zoom.scale();
        }
        assert_eq!((last, zoom.corner()), (0.2, (0, 50)));
        // A wheel that turns slowly gets there too, and one that turns fast does not miss the stop.
        for _ in 0..40 {
            zoom.step(0.25, None);
        }
        assert!((zoom.scale() / 0.2 - STEP.powi(10)).abs() < 0.5);
        zoom.fit();
        zoom.step(8.0, None);
        assert_eq!(zoom.scale(), 1.0);
    }

    #[test]
    fn what_is_under_the_mouse_stays_there() {
        let mut zoom = zoom((6_000, 4_000), (1_200, 900));
        zoom.set(1.0, None);
        assert_eq!(zoom.corner(), (-2_400, -1_550));
        let at = (100.0, 700.0);
        let dot = zoom.under(at);
        for steps in [1.0, 1.0, -1.0, 0.3, -2.0, 5.0] {
            zoom.step(steps, Some(at));
            let now = zoom.under(at);
            assert!((now.0 - dot.0).abs() < 1e-6 && (now.1 - dot.1).abs() < 1e-6);
        }
        // Only at the edge it moves, for nothing beside it is to be seen.
        zoom.fit();
        zoom.step(3.0, Some((0.0, 0.0)));
        assert_eq!(zoom.corner().0, 0);
        assert!(zoom.corner().1 <= 0);
    }

    #[test]
    fn two_clicks_go_there_and_back() {
        let mut large = zoom((6_000, 4_000), (1_200, 900));
        let dot = large.under((300.0, 300.0));
        assert!(large.turn((300.0, 300.0)));
        assert_eq!(large.scale(), 1.0);
        assert_eq!(large.under((600.0, 450.0)), dot);
        assert!(large.turn((0.0, 0.0)));
        assert_eq!(large.scale(), 0.2);
        // In a corner, as near as can be.
        large.turn((0.0, 50.0));
        assert_eq!(large.corner(), (0, 0));

        let mut small = zoom((64, 64), (1_200, 900));
        let before = small;
        assert!(!small.turn((600.0, 450.0)));
        assert_eq!(small, before);
        small.step(1.0, None);
        assert!(small.turn((600.0, 450.0)));
        assert_eq!(small, before);
        // One of just the size of the room is no other case.
        let mut same = zoom((1_200, 900), (1_200, 900));
        assert!(!same.turn((1.0, 1.0)));
    }

    #[test]
    fn it_does_not_go_past_its_edges() {
        let mut zoom = zoom((6_000, 1_000), (1_200, 900));
        zoom.set(0.5, None);
        // It is as high as 500 here, so only sideways.
        assert!(!zoom.go(0, 1));
        assert!(zoom.go(1, 0));
        assert_eq!(zoom.corner(), (-900 - 150, 200));
        for _ in 0..20 {
            zoom.go(1, 0);
        }
        assert_eq!(zoom.corner(), (1_200 - 3_000, 200));
        assert!(!zoom.go(1, 0));
        assert!(zoom.drag((50.4, 9.0)));
        assert_eq!(zoom.corner(), (-1_750, 200));
        assert!(zoom.drag((1e9, 0.0)));
        assert_eq!(zoom.corner(), (0, 200));
    }

    #[test]
    fn a_window_that_changes_keeps_the_size_and_the_middle() {
        let mut zoom = zoom((6_000, 4_000), (1_200, 900));
        zoom.set_room((600, 900));
        assert_eq!(zoom.scale(), 0.1);
        zoom.set_room((1_200, 900));
        zoom.set(0.5, None);
        zoom.go(1, 1);
        let middle = zoom.under((600.0, 450.0));
        zoom.set_room((1_000, 700));
        assert_eq!(zoom.scale(), 0.5);
        assert_eq!(zoom.under((500.0, 350.0)), middle);
        // All of it is larger than that by now.
        zoom.set_room((4_000, 3_000));
        assert!((zoom.scale() - 4_000.0 / 6_000.0).abs() < 1e-12);
        zoom.set_room((1_200, 900));
        assert_eq!(zoom.scale(), 0.2);
    }

    #[test]
    fn it_says_how_large() {
        let mut zoom = zoom((6_000, 4_000), (1_200, 900));
        assert_eq!(zoom.percent(), "20%");
        zoom.scale = 16.0;
        assert_eq!(zoom.percent(), "1,600%");
        for (scale, says) in [
            (0.0333, "3.33%"),
            (0.05, "5%"),
            (0.099_9, "9.99%"),
            (1e-7, "<0.01%"),
        ] {
            zoom.scale = scale;
            assert_eq!(zoom.percent(), says);
        }
    }
}
