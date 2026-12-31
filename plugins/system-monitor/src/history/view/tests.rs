use std::time::Duration;

use super::super::device::Is;
use super::super::segment::tests::{about, minute, segment};
use super::super::segment::Segment;
use super::super::{Kind, Minute};
use super::*;
use crate::disk::tests::Temp;

/// What is read of one item when these minutes are in the files.
pub fn strips(minutes: &[Minute], key: Key) -> Strips {
    let mut all = Vec::new();
    for (n, minutes) in minutes.chunks(60).enumerate() {
        let mut segment = Segment::new(about(n as u64 * 60));
        minutes.iter().for_each(|m| segment.push(m.clone()));
        let column = segment.columns.into_iter().find(|c| c.key == key);
        all.push(column.map(|c| {
            Ok(Arc::new(Strip {
                first: n as u64 * 60,
                cells: c.cells,
                more: c.more,
            }))
        }));
    }
    Strips { key, all }
}

struct Test {
    folder: Folder,
    path: std::path::PathBuf,
    /// Removes it at the end.
    _temp: Temp,
}

impl Test {
    fn new() -> Test {
        let temp = Temp::new();
        Test {
            folder: Folder::new(&temp.0),
            path: temp.0.clone(),
            _temp: temp,
        }
    }

    fn put(&self, segment: &Segment) {
        let file = self.path.join(name(segment.about.first));
        std::fs::write(file, segment.bytes()).unwrap();
    }

    fn index(&self, before: &Index) -> Index {
        Index::read(&self.folder, before).unwrap()
    }
}

const PROCESSORS: Key = Key::only(Kind::Processors);

fn averages(index: &Index, strips: &Strips) -> Vec<Option<f32>> {
    let of = |(n, hour): (usize, &Hour)| {
        let points = strips.points(n, hour.first, 0).take(hour.count as usize);
        let of = |p| match p {
            Point::Value { average, .. } => Some(average),
            _ => None,
        };
        points.map(of).collect::<Vec<_>>()
    };
    index.hours.iter().enumerate().flat_map(of).collect()
}

#[test]
fn all_that_is_there_is_read_and_only_what_is_new_again() {
    let test = Test::new();
    assert!(test.index(&Index::default()).is_empty());
    for n in 0..5 {
        test.put(&segment(n * 60, 60));
    }
    test.put(&segment(300, 7));
    let index = test.index(&Index::default());
    assert_eq!((index.range(), index.hours.len()), ((0, 307), 6));
    assert_eq!(index.time(305).unwrap().minute, 305);
    assert_eq!(index.time(307), None);
    let kinds: Vec<_> = index.items.iter().map(|(key, _)| key.kind).collect();
    assert_eq!(kinds, [Kind::Processors, Kind::Memory, Kind::Disk]);
    assert_eq!(index.boots, [11]);
    let strips = Strips::read(&test.folder, &index, PROCESSORS, None);
    let expected: Vec<_> = (0..307).map(|n| Some(n as f32 / 256.)).collect();
    assert_eq!(averages(&index, &strips), expected);

    // One more, and the first two gone, and what is between is not read again.
    test.put(&segment(300, 8));
    std::fs::write(test.path.join(name(0)), segment(0, 60).without(2).bytes()).unwrap();
    std::fs::write(test.path.join(name(120)), b"other").unwrap();
    let next = test.index(&index);
    assert_eq!(next.range(), (2, 308));
    assert!(Arc::ptr_eq(
        next.hours[2].head.as_ref().unwrap(),
        index.hours[2].head.as_ref().unwrap()
    ));
    let known = Known::new(&index, &strips);
    let again = Strips::read(&test.folder, &next, PROCESSORS, Some(&known));
    let expected: Vec<_> = (2..308).map(|n| Some(n as f32 / 256.)).collect();
    assert_eq!(averages(&next, &again), expected);
}

/// It was not full when it was read, and since then there are two more after it.
#[test]
fn the_last_one_of_before_is_read_again_wherever_it_is_now() {
    let test = Test::new();
    test.put(&segment(0, 60));
    test.put(&segment(60, 10));
    let before = test.index(&Index::default());
    assert_eq!(before.range(), (0, 70));
    for (at, count) in [(60, 60), (120, 60), (180, 60), (240, 5)] {
        test.put(&segment(at, count));
    }
    let now = test.index(&before);
    assert_eq!(now.hours[1].count, 60);
    assert!((0..245).all(|n| now.time(n).is_some()));
}

#[test]
fn one_that_is_damaged_leaves_the_others() {
    let test = Test::new();
    for n in 0..4 {
        test.put(&segment(n * 60, 60));
    }
    for bytes in [&b""[..], &[0; 9000], b"SMHISTRY\x09\0\0\0"] {
        std::fs::write(test.path.join(name(60)), bytes).unwrap();
        let index = test.index(&Index::default());
        assert_eq!(index.range(), (0, 240));
        assert_eq!(index.hours[1].head, Err(Bad::Unreadable));
        assert_eq!((index.hours[1].count, index.time(61)), (60, None));
        let strips = Strips::read(&test.folder, &index, PROCESSORS, None);
        let points: Vec<_> = strips.points(1, 60, 0).take(60).collect();
        assert_eq!(points, [Point::Lost; 60]);
        assert!(averages(&index, &strips)[120..].iter().all(Option::is_some));
    }
    // Its beginning is right, and the values are not.
    let mut bytes = segment(60, 60).bytes();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    std::fs::write(test.path.join(name(60)), &bytes).unwrap();
    let index = test.index(&Index::default());
    let disk = index.items[2].0;
    let strips = Strips::read(&test.folder, &index, disk, None);
    assert_eq!(strips.points(1, 60, 0).next(), Some(Point::Lost));
    // The next one has all of its own.
    let next: Vec<_> = strips.points(2, 120, 2).take(60).collect();
    let own = Point::Value {
        average: 3.,
        most: 4.,
        seconds: 1,
    };
    let none = Point::Gap(Gap::Absent);
    assert_eq!(next, [none, own, none].repeat(20));
}

/// One that is named by a place another has already covers nothing of that, and neither does one beyond all places.
#[test]
fn one_that_is_in_the_way_takes_nothing_from_the_others() {
    let test = Test::new();
    test.put(&segment(0, 60));
    test.put(&segment(60, 20));
    let index = test.index(&Index::default());
    assert_eq!((index.range(), index.is_damaged()), ((0, 80), false));
    for number in [30, 70, u64::MAX, u64::MAX - 1] {
        let file = test.path.join(name(number));
        for bytes in [
            b"nothing of it".to_vec(),
            segment(number.min(70), 60).bytes(),
        ] {
            std::fs::write(&file, bytes).unwrap();
            let index = test.index(&index);
            assert!(index.is_damaged(), "{number}");
            assert!((0..80).all(|n| index.time(n).is_some()), "{number}");
            let ends = index
                .hours
                .windows(2)
                .all(|two| two[0].end() <= two[1].first);
            assert!(ends, "{number}");
        }
        std::fs::remove_file(file).unwrap();
    }
}

#[test]
fn one_that_is_written_anew_between_is_read_as_it_is_now() {
    let test = Test::new();
    test.put(&segment(0, 10));
    let index = test.index(&Index::default());
    let mut now = segment(0, 10).without(4);
    now.push(minute(10));
    std::fs::write(test.path.join(name(0)), now.bytes()).unwrap();
    let strips = Strips::read(&test.folder, &index, PROCESSORS, None);
    let all = averages(&index, &strips);
    assert_eq!(all[..4], [None; 4]);
    let expected: Vec<_> = (4..10).map(|n| Some(n as f32 / 256.)).collect();
    assert_eq!(all[4..], expected);
    let busiest = busiest(&test.folder, &index.hours[0]).unwrap();
    assert_eq!((busiest.first, busiest.tops.len()), (4, 7));
}

#[test]
fn one_with_the_name_of_another_hour_is_not_that_hour() {
    let test = Test::new();
    (0..3).for_each(|n| test.put(&segment(n * 60, 60)));
    // Whole each time, and only not where it belongs: too early, too late, and more than there can be.
    for (from, count) in [(0, 60), (120, 60), (70, 60)] {
        let other = segment(from, count).bytes();
        std::fs::write(test.path.join(name(60)), other).unwrap();
        let index = test.index(&Index::default());
        assert_eq!(index.hours[1].head, Err(Bad::Unreadable), "{from}");
        assert_eq!((index.hours[1].first, index.hours[1].count), (60, 60));
        assert!(index.hours[0].head.is_ok() && index.hours[2].head.is_ok());
    }
    // Of the oldest some may have gone.
    std::fs::write(test.path.join(name(60)), segment(70, 50).bytes()).unwrap();
    assert!(test.index(&Index::default()).hours[1].head.is_ok());
}

#[test]
fn one_begun_anew_is_another_although_its_names_are_the_same() {
    let test = Test::new();
    for n in 0..6 {
        test.put(&segment(n * 60, 60));
    }
    let before = test.index(&Index::default());
    assert_eq!(test.index(&before).salt(), before.salt());
    for n in 0..6 {
        let mut other = Segment::new(about(n * 60));
        other.about.salt = [9; 16];
        (0..60).for_each(|m| other.push(minute(1000 + 60 * n as u32 + m)));
        test.put(&other);
    }
    let now = test.index(&before);
    assert_ne!(now.salt(), before.salt());
    // What is asked for by what was there before is not what is there now.
    let strips = Strips::read(&test.folder, &before, PROCESSORS, None);
    assert!(averages(&before, &strips).iter().all(Option::is_none));
    assert_eq!(
        busiest(&test.folder, &before.hours[0]),
        Err(Bad::Unreadable)
    );
    let salts = now
        .hours
        .iter()
        .map(|h| h.head.as_ref().unwrap().about.salt);
    assert!(salts.eq([[9; 16]; 6]));
}

#[test]
fn a_file_of_another_history_is_none_of_this_one() {
    let test = Test::new();
    (0..3).for_each(|n| test.put(&segment(n * 60, 60)));
    let mut other = segment(60, 60);
    other.about.salt = [9; 16];
    test.put(&other);
    let index = test.index(&Index::default());
    let is: Vec<_> = index.hours.iter().map(|h| h.head.is_ok()).collect();
    assert_eq!(is, [true, false, true]);
    assert_eq!(index.hours[1].head, Err(Bad::Unreadable));
    assert_eq!(index.salt(), Some(about(0).salt));
    assert_eq!((index.hours[1].first, index.hours[1].count), (60, 60));
}

/// Without the thread, one after the other.
fn reading(test: &Test) -> (Reading, Receiver<Got>) {
    let (to, got) = channel();
    let reading = Reading {
        folder: Folder::new(&test.path),
        index: Arc::default(),
        item: PROCESSORS,
        strips: None,
        keys: None,
        is_failed: false,
        tell: Box::new(move |of| drop(to.send(of))),
    };
    (reading, got)
}

#[test]
fn what_cannot_be_listed_is_not_taken_for_what_was_there_before() {
    let test = Test::new();
    test.put(&segment(0, 60));
    let (mut reading, got) = reading(&test);
    // A file where the folder is to be.
    let well = std::mem::replace(&mut reading.folder, Folder::new(test.path.join(name(0))));
    let memory = Key::only(Kind::Memory);
    let mut waiting = Waiting::default();
    waiting.take(Want::New);
    waiting.take(Want::Item(memory));
    while !waiting.is_empty() {
        reading.next(&mut waiting);
    }
    assert!(matches!(got.try_recv(), Ok(Got::Failed(_))));
    assert!(got.try_recv().is_err(), "nothing was seen");
    reading.folder = well;
    waiting.take(Want::New);
    reading.next(&mut waiting);
    assert!(matches!(got.try_recv(), Ok(Got::Seen(_, None))));
    let Ok(Got::Seen(_, Some(strips))) = got.try_recv() else {
        panic!("the one that was wanted meanwhile");
    };
    assert_eq!(strips.key, memory);
}

#[test]
fn devices_have_the_numbers_of_one_history_and_not_of_two() {
    let test = Test::new();
    test.put(&segment(0, 60));
    let (mut reading, got) = reading(&test);
    let mut waiting = Waiting::default();
    waiting.take(Want::New);
    let all: Vec<_> = (0..3).map(|n| (Kind::Network, Is::Network(n))).collect();
    waiting.take(Want::There(all));
    // What there is, and the first of the three.
    (0..2).for_each(|_| reading.next(&mut waiting));
    let mut other = segment(0, 60);
    other.about.salt = [9; 16];
    test.put(&other);
    waiting.take(Want::New);
    while !waiting.is_empty() {
        reading.next(&mut waiting);
    }
    let there = got.try_iter().find_map(|got| match got {
        Got::There(there) => Some(there),
        _ => None,
    });
    let mut keys = Keys::new([9; 16]);
    let expected = (0..3).map(|n| keys.of(Kind::Network, Is::Network(n)).unwrap());
    assert_eq!(there, Some(expected.collect()));
}

#[test]
fn the_thread_tells_what_there_is_and_the_last_that_was_wanted() {
    let test = Test::new();
    let data = Folder::new(&test.path);
    std::fs::create_dir_all(test.path.join(FOLDER)).unwrap();
    let write = |segment: &Segment| {
        let file = test.path.join(FOLDER).join(name(segment.about.first));
        std::fs::write(file, segment.bytes()).unwrap();
    };
    write(&segment(0, 60));
    let (to, got) = channel();
    let viewer = Viewer::start(&data, PROCESSORS, move |of| drop(to.send(of)));
    let next = || got.recv_timeout(Duration::from_secs(10)).unwrap();
    viewer.want(Want::New);
    let Got::Seen(index, None) = next() else {
        panic!("first what there is");
    };
    assert_eq!(index.range(), (0, 60));
    let Got::Seen(_, Some(strips)) = next() else {
        panic!("then the values");
    };
    assert_eq!(strips.key, PROCESSORS);
    let memory = Key::only(Kind::Memory);
    viewer.want(Want::Item(memory));
    let Got::Seen(_, Some(strips)) = next() else {
        panic!("the values of another");
    };
    assert_eq!(
        (strips.key, strips.more(0, 3)),
        (memory, Some((16 << 30) + 3))
    );
    viewer.want(Want::Busiest(12));
    let Got::Busiest(12, Ok(busiest)) = next() else {
        panic!("the busiest");
    };
    assert_eq!(busiest.tops.len(), 60);
    // A device that is there now, by the number it has in this history.
    let is = Is::Network(7);
    let known = Keys::new([7; 16]).of(Kind::Network, is.clone()).unwrap();
    viewer.want(Want::There(vec![(Kind::Network, is)]));
    let Got::There(there) = next() else {
        panic!("which are there");
    };
    assert_eq!(there, HashSet::from([known]));
    write(&segment(60, 1));
    viewer.want(Want::New);
    let Got::Seen(index, Some(strips)) = next() else {
        panic!("both at once");
    };
    assert_eq!(
        (index.range(), strips.more(1, 60)),
        ((0, 61), Some((16 << 30) + 60))
    );
}
