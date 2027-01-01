//! Pictures that move, one after another as the process that reads them makes them.
#![cfg(windows)]

mod common;

use std::io::Cursor;
use std::path::Path;
use std::time::Duration;

use common::make::{self, seen, Dots, Png, Step, BLUE, GREEN, RED, YELLOW};
use common::{next, show, Folder, Moved, Seen};
use safe_read::{Film, Previewer};

const NONE: [u8; 4] = [0; 4];
const HALF: [u8; 4] = [255, 0, 0, 128];

fn film(path: &Path) -> (Previewer, Seen, Film) {
    let (previewer, seen) = show(path);
    let film = seen.content().film.clone();
    let film = film.unwrap_or_else(|| panic!("{}: {:?}", seen.view.name, seen.view.notes()));
    (previewer, seen, film)
}

/// One row of dots.
fn row(dots: &[[u8; 4]]) -> Dots {
    Dots::new((dots.len() as u32, 1), |x, _| dots[x as usize])
}

fn step(at: u32, dots: &[[u8; 4]], time: u16, goes: u8, over: bool) -> Step {
    Step {
        at: (at, 0),
        dots: row(dots),
        time,
        goes,
        over,
    }
}

fn is(dots: Option<Vec<[u8; 4]>>, to: &[[u8; 4]], what: &str) {
    let to: Vec<_> = to.iter().map(|d| seen(*d)).collect();
    // What cannot be seen has no colour.
    let mut dots = dots.unwrap();
    dots.iter_mut()
        .filter(|d| d[3] == 0)
        .for_each(|d| *d = NONE);
    assert_eq!(dots, to, "{what}");
}

#[test]
fn each_picture_is_put_on_what_is_there_as_its_file_says() {
    let folder = Folder::new();
    let size = (4, 1);
    let gif = [
        step(0, &[RED, RED, RED, NONE], 5, 1, true),
        // It goes: nothing is there then.
        step(1, &[GREEN, NONE], 5, 2, true),
        // And after this one it is as before.
        step(2, &[BLUE, BLUE], 5, 3, true),
        step(0, &[YELLOW], 5, 0, true),
    ];
    let mut png = gif.clone();
    for (step, goes) in png.iter_mut().zip([0, 1, 2, 0]) {
        step.goes = goes;
    }
    for (name, content) in [
        ("a.gif", make::gif_film(size, &gif, Some(0))),
        ("a.png", make::png_film(size, &png, 0, None)),
    ] {
        let (_shows, first, film) = film(&folder.file(name, content));
        let round = [
            [RED, RED, RED, NONE],
            [RED, GREEN, RED, NONE],
            [RED, NONE, BLUE, BLUE],
            [YELLOW, NONE, NONE, NONE],
        ];
        is(Some(first.all()), &round[0], name);
        for n in 1..13 {
            let next = next(&film).unwrap();
            is(next.dots, &round[n % 4], &format!("{name} {n}"));
            assert!(!next.last && !next.lost);
        }
    }

    // Seen through by a half, once on what is there and once in its place.
    let steps = |over| {
        [
            step(0, &[BLUE, NONE, GREEN, GREEN], 50, 0, false),
            step(0, &[HALF, HALF, NONE, RED], 50, 0, over),
        ]
    };
    let mixed = [143, 30, 100, 255];
    for over in [true, false] {
        for (name, content) in [
            ("b.png", make::png_film(size, &steps(over), 0, None)),
            ("b.webp", make::webp_film(size, &steps(over), 0)),
        ] {
            let (_shows, _, film) = film(&folder.file(name, content));
            let to = if over {
                [mixed, HALF, GREEN, RED]
            } else {
                [HALF, HALF, NONE, RED]
            };
            is(next(&film).unwrap().dots, &to, &format!("{name} {over}"));
        }
    }
}

/// What a decoder makes of the whole file that puts them together by itself, for one of any size anywhere.
#[test]
fn a_webp_is_what_it_is_when_its_pictures_are_decoded_one_after_another() {
    let folder = Folder::new();
    let size = (96, 64);
    let steps: Vec<Step> = (0..12_u32)
        .map(|n| {
            let part = if n % 4 == 0 { size } else { (30 + n, 20 + n) };
            let at = if n % 4 == 0 { (0, 0) } else { (n * 4, n * 2) };
            Step {
                at,
                dots: Dots::new(part, |x, y| {
                    let seen = if (x / 8 + y / 8) % 3 == 0 { 0 } else { 255 };
                    [(x * n) as u8, (y * 3) as u8, (n * 20) as u8, seen]
                }),
                time: 20 + n as u16,
                goes: u8::from(n % 3 == 1),
                over: n % 2 == 1,
            }
        })
        .collect();
    let bytes = make::webp_film(size, &steps, 0);
    let mut other = image_webp::WebPDecoder::new(Cursor::new(&bytes)).unwrap();
    let mut dots = vec![0; other.output_buffer_size().unwrap()];
    let mut round = Vec::new();
    for _ in 0..steps.len() {
        other.read_frame(&mut dots).unwrap();
        let dots = dots.as_chunks::<4>().0.iter();
        round.push(
            dots.map(|d| if d[3] == 0 { NONE } else { *d })
                .collect::<Vec<_>>(),
        );
    }
    let (_shows, first, film) = film(&folder.file("a.webp", &bytes));
    is(Some(first.all()), &round[0], "the first");
    for n in 1..30 {
        let next = next(&film).unwrap();
        is(next.dots, &round[n % 12], &format!("{n}"));
        assert_eq!(next.time, Duration::from_millis(20 + n as u64 % 12));
    }
}

/// How many are seen until the last one, with that.
fn round(film: &Film) -> u32 {
    let mut count = 0;
    loop {
        let next = next(film).unwrap_or_else(|| panic!("after {count}"));
        count += u32::from(next.dots.is_some());
        if next.last {
            return count;
        }
        assert!(count < 100);
    }
}

#[test]
fn it_is_played_as_often_as_it_says_and_again_when_it_is_asked_for() {
    let folder = Folder::new();
    let size = (4, 1);
    let steps = [RED, GREEN, BLUE].map(|c| step(0, &[c; 4], 100, 0, false));
    for (name, content, plays) in [
        ("0.gif", make::gif_film(size, &steps, None), 1),
        ("1.gif", make::gif_film(size, &steps, Some(3)), 4),
        ("a.png", make::png_film(size, &steps, 3, None), 3),
        ("b.png", make::png_film(size, &steps, 1, None), 1),
        ("a.webp", make::webp_film(size, &steps, 3), 3),
        ("b.webp", make::webp_film(size, &steps, 1), 1),
    ] {
        let (_shows, _, film) = film(&folder.file(name, content));
        assert_eq!(round(&film), plays * 3 - 1, "{name}");
        assert_eq!(round(&film), plays * 3, "{name}, again");
        assert_eq!(round(&film), plays * 3, "{name}, once more");
    }

    // One that has another picture for who knows of no film.
    let other = row(&[YELLOW; 4]);
    let png = make::png_film(size, &steps, 1, Some(&other));
    let (_shows, first, film) = film(&folder.file("c.png", png));
    is(Some(first.all()), &[YELLOW; 4], "the other one");
    assert_eq!(film.time(), Duration::ZERO);
    is(next(&film).unwrap().dots, &[RED; 4], "the first one");
    assert_eq!((round(&film), round(&film)), (2, 3));
}

#[test]
fn what_is_too_short_is_seen_as_long_as_is_usual() {
    let folder = Folder::new();
    let size = (4, 1);
    let ms = [0, 10, 19, 20, 100, 65_535];
    let steps = ms.map(|time| step(0, &[RED; 4], time, 0, false));
    let gif = [0, 1, 1, 2, 10, 6_000].map(|time| step(0, &[RED; 4], time, 0, false));
    for (name, content, long) in [
        ("a.gif", make::gif_film(size, &gif, Some(0)), 60_000),
        ("a.png", make::png_film(size, &steps, 0, None), 65_535),
        ("a.webp", make::webp_film(size, &steps, 0), 65_535),
    ] {
        let (_shows, _, film) = film(&folder.file(name, content));
        let first = film.time().as_millis();
        let rest = (1..7).map(|_| next(&film).unwrap().time.as_millis());
        let all: Vec<_> = [first].into_iter().chain(rest).collect();
        assert_eq!(all, [100, 100, 100, 20, 100, long, 100], "{name}");
    }
}

#[test]
fn what_is_behind_one_that_is_damaged_is_not_seen_and_that_is_said() {
    let folder = Folder::new();
    let size = (64, 64);
    let dots = |n: u32| {
        Dots::new(size, move |x, y| {
            [(x * y) as u8, (x + n) as u8, y as u8, 255]
        })
    };
    let steps: Vec<Step> = (0..5)
        .map(|n| Step {
            at: (0, 0),
            dots: dots(n),
            time: 50,
            goes: 0,
            over: false,
        })
        .collect();
    let coarse: Vec<Step> = steps
        .iter()
        .map(|s| {
            let dots = Dots::new(size, |x, y| s.dots.at(x / 8 * 8, y / 8 * 8));
            Step { dots, ..s.clone() }
        })
        .collect();
    for (name, whole, three) in [
        (
            "a.gif",
            make::gif_film(size, &coarse, Some(0)),
            make::gif_film(size, &coarse[..3], Some(0)),
        ),
        (
            "a.png",
            make::png_film(size, &steps, 0, None),
            make::png_film(size, &steps[..3], 0, None),
        ),
        (
            "a.webp",
            make::webp_film(size, &steps, 0),
            make::webp_film(size, &steps[..3], 0),
        ),
    ] {
        // Within the fourth, once cut there and once with something else in it.
        let at = three.len() + (whole.len() - three.len()) / 4;
        let mut odd = whole.clone();
        // Dots of a WebP that are others are dots as well, so there it is what is before them.
        let wrong = if name == "a.webp" {
            three.len() + 32
        } else {
            at
        };
        odd[wrong..wrong + 60].fill(0xFF);
        for (how, content) in [("cut", &whole[..at]), ("odd", &odd)] {
            let (_shows, first, film) = film(&folder.file(name, content));
            let mut seen: Vec<Moved> = Vec::new();
            while seen.len() < 12 {
                seen.push(next(&film).unwrap_or_else(|| panic!("{name} {how} {}", seen.len())));
            }
            // A part of a GIF may be another picture that is whole, but nothing of it is said to be.
            let lost = seen.iter().position(|s| s.lost);
            let lost = lost.unwrap_or_else(|| panic!("{name} {how}: nothing is said"));
            assert!((1..=4).contains(&lost), "{name} {how}: {lost}");
            let n = seen[lost..]
                .iter()
                .position(|s| s.dots.as_ref() == Some(&first.all()));
            assert!(n.is_some_and(|n| n <= 1), "{name} {how}: it begins anew");
            assert!(seen[lost..].iter().all(|s| s.lost && !s.last));
        }

        // Once only: it stays at the last one that is whole.
        if name == "a.webp" {
            let once = make::webp_film(size, &steps, 1);
            let (_shows, _, film) = film(&folder.file(name, &once[..at]));
            assert_eq!(round(&film), 2);
        }
        // Only the first is whole.
        let begin = whole.len() / 5 + whole.len() / 10;
        let (_shows, first) = show(folder.file(name, &whole[..begin]));
        let film = first.content().film.as_ref();
        assert!(film.is_none_or(|f| next(f).is_none()), "{name}");
    }
}

/// What the numbers of a WebP say of where it ends and where its pictures are.
#[test]
fn a_webp_is_what_is_within_its_length_and_its_size() {
    let folder = Folder::new();
    let of = |at, colour| Step {
        at,
        dots: Dots::new((8, 8), |_, _| colour),
        time: 50,
        goes: 0,
        over: false,
    };
    let steps = [RED, GREEN, BLUE].map(|c| of((0, 0), c));
    let whole = make::webp_film((8, 8), &steps, 0);
    // One more behind its end is no part of it.
    let more = [&whole[..], &make::webp_step(&of((0, 0), YELLOW))].concat();
    let (_shows, first, film) = film(&folder.file("more.webp", more));
    for n in 1..7 {
        let next = next(&film).unwrap();
        assert!(!next.lost);
        is(next.dots, &[[RED, GREEN, BLUE][n % 3]; 64], &format!("{n}"));
    }
    assert!(first.view.notes().is_empty());

    // It ends before it says so, though after a picture that is whole.
    let last = make::webp_step(&steps[2]).len();
    let cut = &whole[..whole.len() - last];
    // And one with a picture that is not within the whole.
    let out = make::webp_film(
        (8, 8),
        &[of((0, 0), RED), of((0, 0), GREEN), of((2, 0), BLUE)],
        0,
    );
    // Or one that begins just before its end.
    let mut part = whole[..whole.len() - last + 4].to_vec();
    let length = (part.len() - 8) as u32;
    part[4..8].copy_from_slice(&length.to_le_bytes());
    for (name, content) in [("cut.webp", cut), ("part.webp", &part), ("out.webp", &out)] {
        let (_shows, _, film) = self::film(&folder.file(name, content));
        let seen: Vec<Moved> = (0..5).map(|_| next(&film).unwrap()).collect();
        assert!(seen[1..].iter().all(|s| s.lost), "{name}");
        for (n, seen) in seen.into_iter().filter(|s| s.dots.is_some()).enumerate() {
            is(
                seen.dots,
                &[[GREEN, RED][n % 2]; 64],
                &format!("{name} {n}"),
            );
        }
    }
}

#[test]
fn one_that_does_not_move_or_is_too_large_to_is_a_picture() {
    let folder = Folder::new();
    let dots = Dots::corners((32, 32));
    let one = Step {
        at: (0, 0),
        dots: dots.clone(),
        time: 50,
        goes: 0,
        over: false,
    };
    let one = std::slice::from_ref(&one);
    for (name, content) in [
        ("a.gif", make::gif_film((32, 32), one, Some(0))),
        ("a.png", make::png_film((32, 32), one, 0, None)),
        ("a.webp", make::webp_film((32, 32), one, 0)),
    ] {
        let (_shows, seen) = show(folder.file(name, content));
        assert!(
            seen.content().film.is_none() && !seen.held().sheet.moves,
            "{name}"
        );
        assert!(seen.view.notes().is_empty());
    }

    // All on it are small, so that it is soon made.
    let small = [RED, GREEN].map(|c| step(0, &[c; 4], 50, 0, false));
    for (size, moves) in [((4_000, 4_000), true), ((4_001, 4_000), false)] {
        for (name, content) in [
            ("b.gif", make::gif_film(size, &small, Some(0))),
            ("b.webp", make::webp_film(size, &small, 0)),
        ] {
            let (_shows, seen) = show(folder.file(name, content));
            assert_eq!(seen.content().film.is_some(), moves, "{name}");
            assert!(seen.held().sheet.moves);
            assert_eq!(seen.held().is_less(), moves, "{name}");
            if let Some(film) = &seen.content().film {
                let next = next(film).unwrap_or_else(|| panic!("{name}"));
                assert_eq!(next.held.unwrap().sheet, seen.held().sheet);
            }
        }
    }
}

/// An interlaced one, and one that is turned and has colours of its own.
#[test]
fn all_of_them_are_as_the_first_one_is() {
    let folder = Folder::new();
    let dots = Dots::corners((48, 32));
    let notes = make::notes(6);
    let png = make::png(
        &dots,
        Png {
            frames: 3,
            notes: Some(&notes),
            ..Png::default()
        },
    );
    let mut encoded = Vec::new();
    let mut encoder = png::Encoder::new(&mut encoded, 48, 32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_animated(3, 0).unwrap();
    let mut writer = encoder.write_header().unwrap();
    for _ in 0..3 {
        writer.write_image_data(&dots.rgb()).unwrap();
    }
    writer.finish().unwrap();
    let gif = make::gif(&dots, 3, true);
    for (name, content, size) in [
        ("a.png", &png, (32, 48)),
        ("b.png", &encoded, (48, 32)),
        ("a.gif", &gif, (48, 32)),
    ] {
        let (_shows, first, film) = film(&folder.file(name, content));
        for _ in 0..4 {
            let next = next(&film).unwrap();
            let held = next.held.unwrap();
            assert_eq!(
                (held.sheet, held.size()),
                (first.held().sheet, size),
                "{name}"
            );
            // The first dot of the others is another one.
            assert_eq!(next.dots.unwrap()[1..], first.all()[1..], "{name}");
        }
    }
}

/// How fast those of the films in the folder that `PREVIEW_FILMS` names are made when nobody waits to see them.
#[test]
#[ignore = "takes a while"]
fn how_fast_they_come() {
    let folder = std::env::var_os("PREVIEW_FILMS").expect("a folder in PREVIEW_FILMS");
    for path in std::fs::read_dir(folder).unwrap() {
        let path = path.unwrap().path();
        let (_shows, _, film) = film(&path);
        let since = std::time::Instant::now();
        let mut each = Vec::new();
        while each.len() < 150 && since.elapsed() < Duration::from_secs(15) {
            let since = std::time::Instant::now();
            next(&film).unwrap();
            each.push(since.elapsed());
        }
        let all = since.elapsed();
        let count = each.len() as u32;
        each.sort();
        let (middle, most) = (each[each.len() / 2], each[each.len() - 1]);
        let name = path.file_name().unwrap().to_string_lossy();
        println!(
            "{name}: {count}, {:?} each, {middle:?}, {most:?}",
            all / count
        );
    }
}

/// As many as `PREVIEW_COUNT` says, 5,000 if it says nothing, of the kind and the side it is run for.
fn many(name: &str, size: (u32, u32)) {
    let count = std::env::var("PREVIEW_COUNT").map_or(5_000_u32, |n| n.parse().unwrap());
    let folder = Folder::new();
    // Now and then all of it is another one, and in between a part, as films are made.
    let of = |n: u32| {
        let (part, at) = if n.is_multiple_of(10) {
            (size, (0, 0))
        } else {
            let part = (size.0 / 4, size.1 / 4);
            (
                part,
                (
                    (n * 14 % (size.0 - part.0)) & !1,
                    (n * 6 % (size.1 - part.1)) & !1,
                ),
            )
        };
        Step {
            at,
            dots: Dots::new(part, |x, y| {
                let is = (x / 40 + y / 40 + n).is_multiple_of(3);
                [
                    if is { 220 } else { 40 },
                    (y / 24 * 16) as u8,
                    (n * 9) as u8,
                    255,
                ]
            }),
            time: 4,
            goes: 0,
            over: true,
        }
    };
    // Twenty of them again and again: it is as long to read, and sooner made.
    let twenty: Vec<Step> = (0..20).map(of).collect();
    let content = if name.ends_with("gif") {
        // What is before the first one and after the last is there once.
        let one = make::gif_film(size, &twenty, Some(0));
        let head = make::gif_film(size, &[], Some(0)).len() - 1;
        let mut all = one[..head].to_vec();
        (0..count / 20).for_each(|_| all.extend(&one[head..one.len() - 1]));
        all.push(b';');
        all
    } else {
        let steps: Vec<u8> = twenty.iter().flat_map(make::webp_step).collect();
        make::webp_around(size, 0, &steps.repeat(count as usize / 20))
    };
    let length = content.len();
    let path = folder.file(name, content);
    drop(twenty);
    // What this test takes by itself is not of the preview.
    let before = common::memory();
    let (_shows, _, film) = film(&path);
    let since = std::time::Instant::now();
    let mut most = [0; 2];
    for n in 1..=count {
        next(&film).unwrap_or_else(|| panic!("{name} {n}"));
        // To ask takes longer than to make a small one.
        if n.is_multiple_of(7) {
            let half = &mut most[usize::from(n > count / 2)];
            // Two that are ready and the one that is made are there with it.
            *half = common::memory().saturating_sub(before).max(*half);
        }
    }
    let mb = most.map(|n| n / 1_000_000);
    println!(
        "{name} {size:?}: {count} of {} MB in {:?}, {mb:?} MB",
        length / 1_000_000,
        since.elapsed()
    );
    assert!(most[1] <= 300_000_000, "{name}: {mb:?}");
    assert!(most[1] <= most[0] + (12 << 20), "it grows: {mb:?}");
}

#[test]
#[ignore = "takes a while"]
fn many_small_ones_of_a_gif_take_no_more_memory_than_a_few() {
    many("a.gif", (640, 360));
}

#[test]
#[ignore = "takes a while"]
fn many_small_ones_of_a_webp_take_no_more_memory_than_a_few() {
    many("a.webp", (640, 360));
}

#[test]
#[ignore = "takes a while"]
fn many_large_ones_of_a_gif_take_no_more_memory_than_a_few() {
    many("a.gif", (4_000, 4_000));
}

#[test]
#[ignore = "takes a while"]
fn many_large_ones_of_a_webp_take_no_more_memory_than_a_few() {
    many("a.webp", (4_000, 4_000));
}
