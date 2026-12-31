use std::sync::Arc;

use super::super::segment::tests::{about, minute, value};
use super::super::segment::{Begun, Head, Segment};
use super::super::view::Bad;
use super::super::{Cell, Key, Kind, Minute};
use super::*;

/// An index as it is read of files with these minutes.
fn index(minutes: &[Minute]) -> Index {
    let hour = |(n, all): (usize, &[Minute])| {
        let first = n as u64 * 60;
        let mut segment = Segment::new(about(first));
        all.iter().for_each(|m| segment.push(m.clone()));
        let Ok(Begun::Whole(head)) = Head::read(&segment.bytes()) else {
            panic!("it is all there");
        };
        Hour {
            number: first,
            first,
            count: all.len() as u64,
            head: Ok(Arc::new(*head)),
        }
    };
    Index {
        hours: minutes.chunks(60).enumerate().map(hour).collect(),
        ..Index::default()
    }
}

/// `count` of one run, each a minute after the other.
fn run(run: u32, at: i64, from: u32, count: u32) -> Vec<Minute> {
    let of = |n: u32| {
        let mut one = minute(from + n);
        (one.time.run, one.time.before) = (run, None);
        one.time.at = at + i64::from(n) * 60_000;
        one
    };
    (0..count).map(of).collect()
}

fn told(track: &Track) -> Vec<(u64, u64, What)> {
    track
        .pieces
        .iter()
        .map(|p| (p.first, p.count, p.what))
        .collect()
}

const ON: What = What::Minutes {
    restarted: false,
    set: false,
};

#[test]
fn what_is_missing_is_between_the_minutes_with_how_long_and_why() {
    let mut all = run(1, 0, 0, 90);
    all[89].time.seconds = 20;
    // Asleep for five minutes and 40 seconds; then the program began anew two hours later, after a start of Windows; then
    // the clock said it was earlier than before.
    let mut slept = run(1, 95 * 60_000, 95, 3);
    slept[0].time.before = Some(Gap::Slept);
    let mut later = run(2, 98 * 60_000 + 7_200_000, 0, 2);
    later[0].time.before = Some(Gap::NotRunning);
    later.iter_mut().for_each(|m| m.time.boot = 12);
    let mut earlier = run(3, 0, 0, 1);
    earlier[0].time.before = Some(Gap::NotRunning);
    earlier[0].time.boot = 12;
    all.extend(slept.into_iter().chain(later).chain(earlier));
    let index = index(&all);
    let track = Track::new(&index, 0, 96);
    let anew = What::Minutes {
        restarted: true,
        set: false,
    };
    let expected = [
        (0, 90, ON),
        (90, 0, What::Gap(Some(5 * 60 + 40), Gap::Slept)),
        (90, 3, ON),
        (93, 0, What::Gap(Some(7200), Gap::NotRunning)),
        (93, 2, anew),
        (95, 0, What::Gap(None, Gap::NotRunning)),
        (95, 1, ON),
    ];
    assert_eq!(told(&track), expected);
    // From somewhere within, what was before it is not in it.
    assert_eq!(told(&Track::new(&index, 90, 93)), [(90, 3, ON)]);

    // The short gap is as long as it was, and the others are as wide as they may be.
    let laid = track.lay(1000., 50.);
    let each = (1000. - 100.) / (90. + 17. / 3. + 6.);
    let wide: Vec<f32> = laid.iter().map(|(from, to)| to - from).collect();
    let expected = [
        90. * each,
        17. / 3. * each,
        3. * each,
        50.,
        2. * each,
        50.,
        each,
    ];
    for (wide, expected) in wide.iter().zip(expected) {
        assert!((wide - expected).abs() < 0.01, "{wide} {expected}");
    }
    assert!((laid[6].1 - 1000.).abs() < 0.01);
    // There may be more of them than there is room for.
    let small = track.lay(100., 50.);
    assert!((small[3].1 - small[3].0 - 15.).abs() < 0.01);
}

#[test]
fn a_clock_that_was_set_is_marked_and_a_little_is_not() {
    for (by, is_set) in [
        (60_000, false),
        (-60_000, false),
        (118_000, false),
        (120_000, true),
        (-120_000, true),
        (-315_360_000_000, true),
        (315_360_000_000, true),
    ] {
        let mut all = run(1, 0, 0, 5);
        all.extend(run(1, 5 * 60_000 + by, 5, 5));
        let track = Track::new(&index(&all), 0, 10);
        let expected = match is_set {
            false => vec![(0, 10, ON)],
            true => {
                let set = What::Minutes {
                    restarted: false,
                    set: true,
                };
                vec![(0, 5, ON), (5, 5, set)]
            }
        };
        assert_eq!(told(&track), expected, "{by}");
        // With a gap there: how long it was is by what passed.
        let mut all = run(1, 0, 0, 5);
        all.extend(run(1, 15 * 60_000 + by, 15, 5));
        all[5].time.before = Some(Gap::Off);
        let track = Track::new(&index(&all), 0, 10);
        let What::Gap(Some(long), Gap::Off) = track.pieces[1].what else {
            panic!("there is a gap");
        };
        let expected = if is_set {
            600
        } else {
            (600 + by / 1000) as u64
        };
        assert_eq!(long, expected, "{by}");
    }
}

#[test]
fn every_one_is_come_to_from_both_ends() {
    let mut all = run(1, 0, 0, 3);
    let mut later = run(2, 86_400_000, 0, 2);
    later[0].time.before = Some(Gap::NotRunning);
    all.extend(later);
    let track = Track::new(&index(&all), 0, 5);
    let expected = [
        Spot::Minute(0),
        Spot::Minute(1),
        Spot::Minute(2),
        Spot::Before(3),
        Spot::Minute(3),
        Spot::Minute(4),
    ];
    let mut at = track.first_spot();
    for spot in expected {
        assert_eq!(at, Some(spot));
        at = track.next(spot, true);
    }
    assert_eq!(at, None);
    let mut at = track.last_spot();
    for spot in expected.iter().rev() {
        assert_eq!(at, Some(*spot));
        at = track.next(*spot, false);
    }
    assert_eq!(at, None);
    assert!(expected.windows(2).all(|two| is_before(two[0], two[1])));
    // And with a pointer, each where it is drawn.
    let laid = track.lay(500., 60.);
    for spot in expected {
        let (from, to) = track.place(&laid, spot).unwrap();
        assert_eq!(track.at(&laid, (from + to) / 2., |_| Some(0.)), Some(spot));
    }
    // Two short stretches side by side, each found from its first pixel to its last.
    let mut all = run(1, 0, 0, 2);
    let mut later = run(2, 120_000, 0, 2);
    later.iter_mut().for_each(|m| m.time.boot += 1);
    all.extend(later);
    let track = Track::new(&index(&all), 0, 4);
    assert_eq!(track.pieces.len(), 2, "{:?}", track.pieces);
    let laid = track.lay(4., 60.);
    for (x, place) in [(0.5, 0), (1.5, 1), (2.1, 2), (2.9, 2), (3.5, 3)] {
        assert_eq!(
            track.at(&laid, x, |_| Some(0.)),
            Some(Spot::Minute(place)),
            "{x}"
        );
    }
    // Of many in one pixel, the highest.
    let all = run(1, 0, 0, 600);
    let track = Track::new(&index(&all), 0, 600);
    let laid = track.lay(6., 60.);
    let most = |place| if place == 234 { Some(9.) } else { Some(1.) };
    assert_eq!(track.at(&laid, 2.9, most), Some(Spot::Minute(234)));
    // The last of them as well, and never one that is drawn in the pixel beside it.
    let most = |place| Some(place as f32);
    assert_eq!(track.at(&laid, 5.1, most), Some(Spot::Minute(599)));
    assert_eq!(track.at(&laid, 2.1, most), Some(Spot::Minute(299)));
    // One alone in its pixel, which is not the one that is there by its length.
    let track = Track::new(&index(&all), 0, 5);
    let laid = track.lay(3., 60.);
    assert_eq!(track.at(&laid, 1.1, |_| Some(0.)), Some(Spot::Minute(2)));
}

/// The clock was set between the first minute and the others, which are not the less in one pixel for that.
#[test]
fn the_highest_of_a_pixel_may_be_on_the_other_side_of_a_mark() {
    let mut all = run(1, 0, 0, 1);
    all.extend(run(1, 3_600_000, 1, 3));
    let track = Track::new(&index(&all), 0, 4);
    assert_eq!(track.pieces.len(), 2);
    let laid = track.lay(2., 60.);
    let most = |place| if place == 1 { Some(9.) } else { Some(1.) };
    assert_eq!(track.at(&laid, 0.25, most), Some(Spot::Minute(1)));
    assert_eq!(track.at(&laid, 0.75, most), Some(Spot::Minute(1)));
    let most = |place| if place == 0 { Some(9.) } else { Some(1.) };
    assert_eq!(track.at(&laid, 0.75, most), Some(Spot::Minute(0)));
    assert_eq!(
        track.at(&laid, 1.5, |place| Some(place as f32)),
        Some(Spot::Minute(3))
    );
}

/// What is drawn there is what is found there, at the ends as well.
#[test]
fn what_is_missing_is_found_wherever_it_is_drawn() {
    let (mut index, strips) = of_processors(&[value(0.5, 0.5, 60); 180]);
    for (hour, xs) in [(0, [0.5, 2.5]), (1, [48.6, 51.4]), (2, [97.5, 99.5])] {
        let was = std::mem::replace(&mut index.hours[hour].head, Err(Bad::Unreadable));
        let track = Track::new(&index, 0, 180);
        let mut laid = track.lay(100., 50.);
        // As if it was only a moment of all that.
        let (from, to) = [(0., 1.), (49.5, 50.5), (99., 100.)][hour];
        let n = track
            .pieces
            .iter()
            .position(|p| p.what == What::Lost)
            .unwrap();
        laid[n] = (from, to);
        if n > 0 {
            laid[n - 1].1 = from;
        }
        if n + 1 < laid.len() {
            laid[n + 1].0 = to;
        }
        let gaps = plot((&track, &laid), &index, &strips, 0, 1.).gaps;
        assert_eq!(gaps.len(), 1);
        for x in xs {
            assert!((gaps[0].0..gaps[0].1).contains(&x), "{x} {gaps:?}");
            let spot = track.at(&laid, x, |_| Some(0.));
            assert_eq!(spot, Some(Spot::Lost(hour as u64 * 60)), "{x}");
        }
        let beside = if hour == 0 { 3.5 } else { gaps[0].0 - 0.5 };
        assert!(matches!(
            track.at(&laid, beside, |_| Some(0.)),
            Some(Spot::Minute(_))
        ));
        index.hours[hour].head = was;
    }
}

/// Of one line there is nothing for a minute, and that is drawn wider than the minute is.
#[test]
fn a_minute_without_a_value_is_found_wherever_its_gap_is_drawn() {
    let has = |missing: &[u64], place: u64| (!missing.contains(&place)).then_some(1.);
    for (missing, xs) in [
        (
            &[50][..],
            &[
                (48.9, 48),
                (49.1, 50),
                (49.5, 50),
                (50.5, 50),
                (51.9, 50),
                (52.1, 52),
            ][..],
        ),
        // At the ends it is drawn inwards.
        (&[0], &[(0.1, 0), (2.9, 0), (3.1, 3)]),
        (&[99], &[(96.9, 96), (97.1, 99), (99.9, 99)]),
        // Of two the nearer one.
        (&[50, 51], &[(49.1, 50), (50.5, 50), (51.5, 51), (52.9, 51)]),
    ] {
        let cell = |n| match missing.contains(&n) {
            true => Cell::Gap(Gap::DeviceAsleep),
            false => value(0.5, 0.5, 60),
        };
        let (index, strips) = of_processors(&(0..100).map(cell).collect::<Vec<_>>());
        let track = Track::new(&index, 0, 100);
        let laid = track.lay(100., 50.);
        let gaps = plot((&track, &laid), &index, &strips, 0, 1.).gaps;
        for (x, place) in xs {
            let spot = track.at(&laid, *x, |n| has(missing, n));
            assert_eq!(spot, Some(Spot::Minute(*place)), "{x} of {missing:?}");
            let is_drawn = gaps.iter().any(|(from, to)| (*from..*to).contains(x));
            assert_eq!(is_drawn, missing.contains(place), "{x} of {missing:?}");
        }
    }
    // With many in one pixel, too: a gap is over the highest.
    let (index, _) = of_processors(&[value(0.5, 0.5, 60); 600]);
    let track = Track::new(&index, 0, 600);
    let laid = track.lay(6., 60.);
    let most = |place| (place != 250).then_some(if place == 230 { 9. } else { 1. });
    assert_eq!(track.at(&laid, 2.4, most), Some(Spot::Minute(250)));
}

fn of_processors(cells: &[Cell]) -> (Index, Strips) {
    let mut all = run(1, 0, 0, cells.len() as u32);
    for (one, cell) in all.iter_mut().zip(cells) {
        one.items.retain(|i| i.key.kind == Kind::Processors);
        one.items[0].cells = vec![*cell];
    }
    let index = index(&all);
    let strips = super::super::view::tests::strips(&all, Key::only(Kind::Processors));
    (index, strips)
}

#[test]
fn the_highest_and_the_gaps_are_seen_and_told_however_little_room_there_is() {
    let mut cells = vec![value(0.25, 0.25, 60); 1440];
    cells[700] = value(0.5, 1., 10);
    cells[900] = Cell::Gap(Gap::Unavailable);
    cells[1200] = value(0., 0., 60);
    let (index, strips) = of_processors(&cells);
    let track = Track::new(&index, 0, 1440);
    let is = summary(&track, &index, &strips, 0);
    assert_eq!(is.range, Some((0., 1., 700)));
    assert_eq!((is.gaps, is.unsure), (60, 0));

    let laid = track.lay(100., 50.);
    let plot = plot((&track, &laid), &index, &strips, 0, 1.);
    let highest = |runs: &[Vec<At>]| runs.iter().flatten().map(|at| at.1).fold(0., f32::max);
    assert_eq!((highest(&plot.average), highest(&plot.most)), (0.5, 1.));
    assert_eq!((plot.average.len(), plot.gaps.len()), (2, 1));
    let (from, to) = plot.gaps[0];
    assert!(to - from >= LEAST && (from..to).contains(&62.5));
    assert!(plot.most.iter().map(Vec::len).sum::<usize>() <= 102);
}

#[test]
fn a_file_that_cannot_be_read_is_a_gap_of_its_own() {
    let (mut index, strips) = of_processors(&[value(0.5, 0.5, 60); 180]);
    index.hours[1].head = Err(Bad::Unreadable);
    let track = Track::new(&index, 0, 180);
    assert_eq!(
        told(&track),
        [(0, 60, ON), (60, 60, What::Lost), (120, 60, ON)]
    );
    assert_eq!(track.next(Spot::Minute(59), true), Some(Spot::Lost(60)));
    assert_eq!(track.next(Spot::Lost(60), true), Some(Spot::Minute(120)));
    // How long it was cannot be told.
    let is = summary(&track, &index, &strips, 0);
    assert_eq!((is.gaps, is.unsure), (0, 1));
    let laid = track.lay(180., 50.);
    let plot = plot((&track, &laid), &index, &strips, 0, 1.);
    assert_eq!(
        (plot.average.len(), &plot.gaps[..]),
        (2, &[(60., 120.)][..])
    );
    // Only as much of it as is within what is shown.
    let some = told(&Track::new(&index, 90, 150));
    assert_eq!(some, [(90, 30, What::Lost), (120, 30, ON)]);
    let some = told(&Track::new(&index, 30, 90));
    assert_eq!(some, [(30, 30, ON), (60, 30, What::Lost)]);
}

#[test]
fn a_file_that_is_not_there_is_as_one_that_cannot_be_read() {
    let (mut index, strips) = of_processors(&[value(0.5, 0.5, 60); 180]);
    index.hours.remove(1);
    let track = Track::new(&index, 0, 180);
    assert_eq!(
        told(&track),
        [(0, 60, ON), (60, 60, What::Lost), (120, 60, ON)]
    );
    let mut places = Vec::new();
    track.each(&index, &strips, 0, |_, place, _, _| places.push(place));
    let expected: Vec<u64> = (0..60).chain(120..180).collect();
    assert_eq!(places, expected);
    // Where it is the last of what is shown, and all of it.
    let some = told(&Track::new(&index, 30, 90));
    assert_eq!(some, [(30, 30, ON), (60, 30, What::Lost)]);
    let all = told(&Track::new(&index, 70, 110));
    assert_eq!(all, [(70, 40, What::Lost)]);
}

#[test]
fn what_is_shown_ends_with_the_newest_or_where_the_person_went() {
    assert_eq!(shown((10, 500), Some(60), None), (440, 500));
    assert_eq!(shown((10, 500), Some(60), Some(200)), (140, 200));
    assert_eq!(shown((10, 500), Some(60), Some(20)), (10, 70));
    assert_eq!(shown((10, 500), Some(60), Some(900)), (440, 500));
    assert_eq!(shown((10, 40), Some(60), None), (10, 40));
    assert_eq!(shown((10, 500), None, Some(60)), (10, 500));
    assert_eq!(shown((0, 0), Some(60), None), (0, 0));
}
