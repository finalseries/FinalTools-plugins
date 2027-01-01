use super::*;
use crate::metrics::outside;

pub fn name(text: &str) -> Name {
    Some(Arc::new(Outside::of(text, outside::LONG)))
}

pub fn value(average: f32, most: f32, seconds: u8) -> Cell {
    Cell::Value {
        average,
        most,
        seconds,
    }
}

pub fn about(first: u64) -> About {
    About {
        first,
        salt: [7; 16],
        agreed: Some(720 * 60),
        after: None,
    }
}

/// The `n`th of a run, by which all that is in it can be told.
pub fn minute(n: u32) -> Minute {
    let part = |key, cells, more| Part {
        key,
        name: name("以太网"),
        cells,
        more,
    };
    let disk = Key {
        kind: Kind::Disk,
        id: 5,
    };
    let mut items = vec![
        part(
            Key::only(Kind::Processors),
            vec![value(n as f32 / 256., 1., 60)],
            0,
        ),
        part(
            Key::only(Kind::Memory),
            vec![value(1e9, 2e9, 60)],
            (16 << 30) + u64::from(n),
        ),
    ];
    if n % 3 == 1 {
        let cells = vec![
            Cell::Gap(Gap::DeviceAsleep),
            value(0., 0., 30),
            value(3., 4., 1),
        ];
        items.push(part(disk, cells, 0));
    }
    let program = |pid, text| Program {
        pid,
        created: 1 << 60 | u64::from(n / 7),
        boot: 11,
        name: name(text),
    };
    let busy = |program, average| Busy {
        program,
        average,
        seconds: 60,
    };
    Minute {
        time: Time {
            at: 1_798_450_200_000 + i64::from(n) * 60_000,
            minute: n,
            run: 3,
            boot: 11,
            seconds: 60,
            before: n.is_multiple_of(10).then_some(Gap::Slept),
        },
        items,
        programs: vec![program(4 + n, "a.exe"), program(9, "\u{202e}程序")],
        tops: [
            Top {
                all: vec![busy(0, 0.5), busy(1, 0.25)],
                uncounted: 2,
            },
            Top::default(),
            Top {
                all: vec![busy(1, 7.)],
                uncounted: n as u16,
            },
        ],
    }
}

pub fn segment(first: u64, count: u32) -> Segment {
    let mut segment = Segment::new(about(first));
    (0..count).for_each(|n| segment.push(minute(first as u32 + n)));
    segment
}

#[test]
fn what_is_written_is_what_is_read() {
    let segment = segment(100, 60);
    let bytes = segment.bytes();
    let again = Segment::read(&bytes).unwrap();
    assert_eq!(again, segment);
    assert_eq!(again.bytes(), bytes);
    for n in 0..60 {
        assert_eq!(again.minute(n as usize), minute(100 + n));
    }
    // The same minutes, whatever was before them.
    let rest = segment.without(23);
    assert_eq!((rest.about.first, rest.len()), (123, 37));
    for n in 0..37 {
        assert_eq!(rest.minute(n as usize), minute(123 + n));
    }
    assert!(rest.bytes().len() < bytes.len());
    assert_eq!(Segment::read(&rest.bytes()), Ok(rest));
}

#[test]
fn the_beginning_says_where_the_rest_is() {
    let segment = segment(0, 60);
    let bytes = segment.bytes();
    let Ok(Begun::More(needed)) = Head::read(&bytes[..120]) else {
        panic!("it is not enough");
    };
    let Ok(Begun::Whole(head)) = Head::read(&bytes[..needed as usize]) else {
        panic!("it is enough");
    };
    assert_eq!(head.times, segment.times);
    for ((key, _, place), column) in head.items.iter().zip(&segment.columns) {
        let own = &bytes[place.at as usize..(place.at + place.long) as usize];
        let (cells, more) = head.values(*key, *place, own).unwrap();
        assert_eq!((&cells, &more), (&column.cells, &column.more));
    }
    let (at, long) = head.place_of_programs();
    let both = head.both(&bytes[at as usize..(at + long) as usize]);
    assert_eq!(both, Ok((segment.programs, segment.tops)));
}

#[test]
fn no_change_of_any_byte_goes_unseen_and_none_breaks_the_program() {
    let bytes = segment(0, 5).bytes();
    for at in 0..bytes.len() {
        let mut other = bytes.clone();
        other[at] ^= 0x55;
        assert!(Segment::read(&other).is_err(), "at {at}");
        assert!(Segment::read(&bytes[..at]).is_err(), "cut at {at}");
    }
    let mut longer = bytes.clone();
    longer.push(0);
    assert!(Segment::read(&longer).is_err());
    assert!(Segment::read(&vec![0; bytes.len()]).is_err());
    let mut newer = bytes;
    newer[8] = 2;
    assert_eq!(Segment::read(&newer), Err(Unreadable::Newer));
}

/// Numbers that no version writes, with the right sum.
#[test]
fn what_makes_no_sense_is_not_taken_for_a_value() {
    let mut segment = segment(0, 1);
    for (average, seconds) in [(f32::NAN, 1), (-1., 1), (f32::INFINITY, 1), (1., 61)] {
        segment.columns[0].cells[0] = value(average, 1., seconds);
        assert_eq!(Segment::read(&segment.bytes()), Err(Unreadable::Broken));
    }
    segment.columns[0].cells[0] = value(1., 1., 0);
    assert!(Segment::read(&segment.bytes()).is_ok());
    segment.tops[0][0].all[0].program = 9;
    assert_eq!(Segment::read(&segment.bytes()), Err(Unreadable::Broken));
}
