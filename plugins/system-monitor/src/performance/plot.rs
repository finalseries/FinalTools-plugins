//! Where the lines, the points and the gaps of a curve are when it is so many pixels wide (SM-REQ-619, 620, 622, 624).

use std::time::{Duration, Instant};

use super::series::Stretch;

/// The least that is drawn of a gap, so that it is seen however short it was.
const GAP: f32 = 3.;

/// From left to right in pixels, and from 0 to 1 upwards.
pub type At = (f32, f32);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plot {
    /// Each is one line; of a single value there is one point, which is drawn as such.
    pub runs: Vec<Vec<At>>,
    pub gaps: Vec<(f32, f32)>,
}

/// Where a moment is in the last `range` before `at`, from 0 at the left to 1. By how long ago it was: when the range begins
/// may be before Windows' own count of time does.
pub fn share(of: Instant, range: Duration, at: Instant) -> f32 {
    let ago = at.saturating_duration_since(of).as_secs_f64();
    (1. - ago / range.as_secs_f64().max(1e-3)).max(0.) as f32
}

/// `top` is the value at the top.
pub fn plot(stretches: &[Stretch], range: Duration, at: Instant, wide: f32, top: f64) -> Plot {
    let x = |t: Instant| share(t, range, at) * wide;
    let mut plot = Plot::default();
    let mut is_on = false;
    for (n, stretch) in stretches.iter().enumerate() {
        let Ok(value) = stretch.what else {
            let (from, to) = (x(stretch.from), x(stretch.to));
            let more = (GAP - (to - from)).max(0.) / 2.;
            let from = (from - more).clamp(0., (wide - GAP).max(0.));
            let to = (to + more).max(from + GAP).min(wide);
            match plot.gaps.last_mut() {
                Some(last) if last.1 >= from => last.1 = last.1.max(to),
                _ => plot.gaps.push((from, to)),
            }
            is_on = false;
            continue;
        };
        let here = (x(stretch.to), (value.value / top) as f32);
        if !is_on {
            let mut run = Vec::new();
            // It was read before what is shown begins and goes on into it: the reading stands for that, too.
            let is_from_before = at.saturating_duration_since(stretch.from) >= range;
            if n == 0 && is_from_before && stretch.to > stretch.from {
                run.push((0., here.1));
            }
            plot.runs.push(run);
            is_on = true;
        }
        if let Some(run) = plot.runs.last_mut() {
            match run.last_mut() {
                // Of several in one place the highest is left.
                Some(last) if last.0.floor() == here.0.floor() && last.0 > 0. => {
                    if here.1 > last.1 {
                        *last = here;
                    }
                }
                _ => run.push(here),
            }
        }
    }
    plot
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::series::tests::{read, SECOND};
    use super::super::series::{Point, Series, Why};
    use super::*;

    fn of(points: &[Point], every: Duration, long: Duration, wide: f32, top: f64) -> Plot {
        let began = Instant::now();
        let mut series = Series::new(began);
        for (n, point) in points.iter().enumerate() {
            series.push(read(began + every * n as u32), vec![*point], 0);
        }
        let at = began + every * (points.len() - 1) as u32;
        plot(&series.stretches(0, long, at, None), long, at, wide, top)
    }

    const NONE: Point = Err(Why::Reading);

    #[test]
    fn no_line_goes_over_a_gap_and_one_value_is_a_point() {
        let points = [Ok(1.), Ok(0.), NONE, Ok(2.), NONE, NONE, Ok(1.), Ok(1.)];
        let plot = of(&points, SECOND, SECOND * 7, 70., 2.);
        let runs = [
            vec![(0., 0.5), (10., 0.)],
            vec![(30., 1.)],
            vec![(60., 0.5), (70., 0.5)],
        ];
        let is_near = |a: &At, b: &At| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01;
        assert_eq!(plot.runs.len(), 3);
        for (run, expected) in plot.runs.iter().zip(&runs) {
            assert_eq!(run.len(), expected.len());
            assert!(
                run.iter().zip(expected).all(|(a, b)| is_near(a, b)),
                "{run:?}"
            );
        }
        assert!(is_near(&plot.gaps[0], &(10., 20.)) && is_near(&plot.gaps[1], &(30., 50.)));
    }

    #[test]
    fn a_peak_and_a_gap_are_seen_however_little_room_there_is() {
        let mut points = vec![Ok(0.); 600];
        points[200] = Ok(10e9);
        points[400] = NONE;
        let plot = of(&points, SECOND, SECOND * 599, 150., 10e9);
        let high = plot.runs.iter().flatten().filter(|at| at.1 == 1.).count();
        assert_eq!((high, plot.runs.len(), plot.gaps.len()), (1, 2, 1));
        let (from, to) = plot.gaps[0];
        assert!(
            to - from >= GAP && (from..to).contains(&100.),
            "{from} {to}"
        );
        assert!(plot.runs.iter().map(Vec::len).sum::<usize>() <= 153);
    }

    #[test]
    fn what_began_before_goes_on_at_the_left_edge() {
        let plot = of(&[Ok(1.); 20], SECOND, Duration::from_millis(9500), 95., 1.);
        assert_eq!(plot.runs.len(), 1);
        assert_eq!(plot.runs[0][0], (0., 1.));
        assert!(plot.gaps.is_empty());
    }
}
