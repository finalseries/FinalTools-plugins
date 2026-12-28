//! Files of all formats, read by the process that reads and seen as the window has them.
#![cfg(windows)]

mod common;

use common::make::{self, seen, Dots, Png, BLUE, GREEN, RED, YELLOW};
use common::{see, Folder, Seen};
use safe_read::kind::Format;
use safe_read::reason::Limit;
use safe_read::{Reason, Why};

const HEIC: &[u8] = include_bytes!("../samples/small.heic");
const AVIF: &[u8] = include_bytes!("../samples/small.avif");

/// The four corners are what they are, a little way in: what is not exact may mix them where they meet.
#[track_caller]
fn has_corners(seen: &Seen, (w, h): (u32, u32)) {
    assert_eq!(seen.held().size(), (w, h), "{}", seen.view.name);
    for (x, y, is) in [
        (2, 2, RED),
        (w - 3, 2, GREEN),
        (2, h - 3, BLUE),
        (w - 3, h - 3, YELLOW),
    ] {
        seen.near(x, y, make::seen(is));
    }
}

#[test]
fn all_formats_are_shown_as_they_are() {
    let folder = Folder::new();
    let dots = Dots::corners((48, 32));
    let png = make::png(&dots, Png::default());
    let jpeg = make::jpeg(&dots, None);
    let waits = make::jpeg_so(&dots, None, None, true);
    let gif = make::gif(&dots, 1, false);
    let webp = make::webp(&dots, false, None, None);
    let bmp = make::bmp(&dots);
    let tiff = make::tiff(std::slice::from_ref(&dots), None);
    let ico = make::ico(&[(dots.clone(), false)]);
    for (name, content, format) in [
        ("a.png", &png, Format::Png),
        ("a.apng", &png, Format::Png),
        ("a.jpg", &jpeg, Format::Jpeg),
        ("a.jpeg", &waits, Format::Jpeg),
        ("a.jpe", &jpeg, Format::Jpeg),
        ("a.jfif", &jpeg, Format::Jpeg),
        ("a.gif", &gif, Format::Gif),
        ("b.gif", &make::gif(&dots, 1, true), Format::Gif),
        ("a.webp", &webp, Format::WebP),
        ("a.bmp", &bmp, Format::Bmp),
        ("a.dib", &bmp, Format::Bmp),
        ("a.tif", &tiff, Format::Tiff),
        ("a.tiff", &tiff, Format::Tiff),
        ("a.ico", &ico, Format::Ico),
    ] {
        let seen = see(folder.file(name, content));
        has_corners(&seen, dots.size);
        assert_eq!(seen.format(), format, "{name}");
        // By this the preview knows that it is a picture, and no text.
        assert_eq!(seen.content().format, Some(format), "{name}");
        assert!(
            seen.view.notes().is_empty(),
            "{name}: {:?}",
            seen.view.notes()
        );
        assert!(!seen.held().is_clear() && !seen.held().is_less());
        // What is not made smaller for that is what it was, dot for dot.
        if format != Format::Jpeg {
            let all: Vec<_> = dots.dots.iter().map(|d| make::seen(*d)).collect();
            assert!(seen.all() == all, "{name}");
        }
    }
}

/// Windows may have no codec for these, as on a server. Then it says so.
#[test]
fn what_windows_lacks_is_said_and_what_it_has_is_shown() {
    let folder = Folder::new();
    for (name, content, format) in [
        ("a.heic", HEIC, Format::Heic),
        ("a.heif", HEIC, Format::Heic),
        ("a.avif", AVIF, Format::Avif),
        ("a.jpg", HEIC, Format::Heic),
    ] {
        let seen = see(folder.file(name, content));
        match seen.why() {
            Some(why) => assert_eq!(why, Why::NoSupport(format), "{name}"),
            None => assert_eq!(seen.format(), format, "{name}"),
        }
        let wrong = (name == "a.jpg").then_some(format);
        assert_eq!(seen.view.actual, wrong);
    }
}

#[test]
fn it_is_the_right_way_up_whatever_the_note_says() {
    let folder = Folder::new();
    let dots = Dots::corners((48, 32));
    for turn in 0..=9_u16 {
        let stored = dots.stored(turn.into());
        let notes = make::notes(turn);
        let notes = Some(notes.as_slice());
        let png = Png {
            notes,
            ..Png::default()
        };
        for (name, content) in [
            ("a.jpg", make::jpeg(&stored, notes)),
            ("a.png", make::png(&stored, png)),
            ("a.webp", make::webp(&stored, false, notes, None)),
            (
                "a.tif",
                make::tiff(std::slice::from_ref(&stored), Some(turn)),
            ),
        ] {
            let path = folder.file(name, &content);
            has_corners(&see(&path), dots.size);
            assert!(std::fs::read(&path).unwrap() == content, "it was changed");
        }
    }
    // Notes that are none are no reason not to show it.
    for notes in [&b"II\x2A\0\xFF\xFF\xFF\xFF"[..], b"nothing", b""] {
        has_corners(
            &see(folder.file("b.jpg", make::jpeg(&dots, Some(notes)))),
            dots.size,
        );
    }
}

#[test]
fn png_orientation_beyond_the_head() {
    let folder = Folder::new();
    let dots = Dots::corners((48, 32));
    let stored = dots.stored(6);
    // The notes start in the 4 KiB head, but the directory with the orientation is beyond it.
    let mut notes = make::notes(6);
    let directory = notes.split_off(8);
    notes[4..8].copy_from_slice(&4096_u32.to_le_bytes());
    notes.resize(4096, 0);
    notes.extend(directory);
    let png = Png {
        notes: Some(&notes),
        ..Png::default()
    };
    let path = folder.file("a.png", make::png(&stored, png));
    has_corners(&see(path), dots.size);

    let animated = make::png(&stored, Png { frames: 3, ..png });
    let (_previewer, first) = common::show(folder.file("moving.png", animated));
    has_corners(&first, dots.size);
    let film = first.content().film.as_ref().unwrap();
    // The other frames, including the first one again after rewinding, use Tape.
    for _ in 0..3 {
        let frame = common::next(film).unwrap();
        assert_eq!(frame.held.unwrap().sheet, first.held().sheet);
        assert_eq!(frame.dots.unwrap(), first.all());
    }
}

#[test]
fn what_can_be_seen_through_is_as_clear_as_it_was() {
    let folder = Folder::new();
    let dots = Dots::new((40, 30), |x, _| match x / 10 {
        0 => [200, 100, 50, 0],
        1 => [200, 100, 50, 128],
        2 => [255, 255, 255, 255],
        _ => [0, 0, 0, 255],
    });
    let clear = Png {
        clear: true,
        ..Png::default()
    };
    for (name, content) in [
        ("a.png", make::png(&dots, clear)),
        ("a.webp", make::webp(&dots, true, None, None)),
        ("a.ico", make::ico(&[(dots.clone(), true)])),
        ("b.ico", make::ico(&[(dots.clone(), false)])),
    ] {
        let seen = see(folder.file(name, content));
        assert!(seen.held().is_clear(), "{name}");
        assert_eq!(seen.dot(5, 5)[3], 0, "{name}");
        seen.near(15, 5, make::seen([200, 100, 50, 128]));
        seen.near(25, 5, [255; 4]);
        seen.near(35, 5, [0, 0, 0, 255]);
    }
    // A GIF has dots that are not there, and none that are half there; and all of it may be so.
    let gif = Dots::new((40, 30), |x, _| if x < 20 { [0; 4] } else { RED });
    let shown = see(folder.file("a.gif", make::gif(&gif, 1, false)));
    assert_eq!((shown.dot(5, 5)[3], shown.dot(30, 5)), (0, seen(RED)));
    let none = Dots::new((40, 30), |_, _| [0; 4]);
    let shown = see(folder.file("none.png", make::png(&none, clear)));
    assert_eq!(shown.held().size(), (40, 30));
    assert!(shown.all().iter().all(|d| d[3] == 0));
}

#[test]
fn colours_are_what_the_file_means_by_them() {
    let folder = Folder::new();
    // On a screen with more colours the same red has less of the number for red.
    let wide = moxcms::ColorProfile::new_display_p3().encode().unwrap();
    let dots = Dots::new((32, 32), |_, _| [200, 60, 50, 255]);
    let p3 = [218, 40, 38, 255];
    let of = |icc| Png {
        icc,
        ..Png::default()
    };
    let files = [
        ("p3.png", make::png(&dots, of(Some(&wide))), p3),
        ("p3.jpg", make::jpeg_so(&dots, None, Some(&wide), false), p3),
        ("p3.webp", make::webp(&dots, false, None, Some(&wide)), p3),
        (
            "p3.tif",
            make::tiff_so(std::slice::from_ref(&dots), None, Some(&wide)),
            p3,
        ),
        ("none.png", make::png(&dots, of(None)), dots.dots[0]),
        (
            "bad.png",
            make::png(&dots, of(Some(&wide[..200]))),
            dots.dots[0],
        ),
        (
            "bad.jpg",
            make::jpeg_so(&dots, None, Some(b"nothing"), false),
            dots.dots[0],
        ),
    ];
    for (name, content, is) in files {
        let shown = see(folder.file(name, content));
        shown.near(9, 9, seen(is));
    }
}

#[test]
fn other_ways_to_say_a_colour_are_seen_as_it() {
    let folder = Folder::new();
    let encode = |how, dots: &[u8]| {
        let mut to = Vec::new();
        let encoder = jpeg_encoder::Encoder::new(&mut to, 95);
        encoder.encode(dots, 32, 32, how).unwrap();
        to
    };
    let gray = encode(jpeg_encoder::ColorType::Luma, &[90; 32 * 32]);
    see(folder.file("gray.jpg", gray)).near(9, 9, [90, 90, 90, 255]);
    // Much yellow ink and no other.
    let inks = [0, 0, 230, 0].repeat(32 * 32);
    let [b, g, r, _] =
        see(folder.file("inks.jpg", encode(jpeg_encoder::ColorType::Cmyk, &inks))).dot(9, 9);
    assert!(r > 200 && g > 180 && b < 120, "{r} {g} {b}");

    let mut deep = Vec::new();
    let mut encoder = png::Encoder::new(&mut deep, 32, 32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Sixteen);
    let mut writer = encoder.write_header().unwrap();
    let dot = [200_u16 * 257, 60 * 257, 50 * 257].map(u16::to_be_bytes);
    writer
        .write_image_data(&dot.as_flattened().repeat(32 * 32))
        .unwrap();
    writer.finish().unwrap();
    see(folder.file("deep.png", deep)).near(9, 9, [50, 60, 200, 255]);
}

#[test]
fn a_file_that_ends_early_shows_what_there_is_of_it() {
    let folder = Folder::new();
    // Not so plain that all of it is in the first half.
    let dots = Dots::new((320, 240), |x, y| {
        let n = (x * 7919 + y * 104_729) % 251;
        [n as u8, (n * 3) as u8, (y % 256) as u8, 255]
    });
    let clear = Png {
        clear: true,
        ..Png::default()
    };
    for (name, content) in [
        ("a.jpg", make::jpeg(&dots, None)),
        ("b.jpg", make::jpeg_so(&dots, None, None, true)),
        ("a.png", make::png(&dots, Png::default())),
        ("b.png", make::png(&dots, clear)),
        ("a.gif", make::gif(&Dots::corners((320, 240)), 1, false)),
        ("a.tif", make::tiff(std::slice::from_ref(&dots), None)),
        ("a.webp", make::webp(&dots, false, None, None)),
        ("a.bmp", make::bmp(&dots)),
        ("a.ico", make::ico(&[(Dots::corners((64, 64)), false)])),
    ] {
        let seen = see(folder.file(name, &content[..content.len() / 2]));
        match seen.why() {
            Some(why) => assert_eq!(why, Why::Failed(Reason::Damaged), "{name}"),
            None => {
                let partial = seen.content().partial.expect(name);
                assert_eq!(partial.why, Some(Reason::Damaged), "{name}");
                assert!(!seen.view.notes().is_empty());
                let held = seen.held();
                assert!(held.rows() > 0, "{name}");
                // What is missing is nothing, and not black.
                if !held.has_all() {
                    assert_eq!(seen.dot(9, 239), [0; 4], "{name}");
                }
            }
        }
        if ["a.jpg", "a.png", "b.png", "a.gif"].contains(&name) {
            let rows = seen.held().rows();
            assert!((60..200).contains(&rows), "{name}: {rows}");
        }
    }
}

#[test]
fn of_many_pictures_one_is_shown_and_all_are_counted() {
    let folder = Folder::new();
    let one = |side: u32, c| Dots::new((side, side), move |_, _| c);
    let pages = [one(20, RED), one(20, GREEN), one(20, BLUE)];
    let shown = see(folder.file("a.tif", make::tiff(&pages, None)));
    let sheet = shown.held().sheet;
    assert_eq!(
        (sheet.which, sheet.count, shown.dot(5, 5)),
        (1, 3, seen(RED))
    );
    // The largest, wherever it is.
    for (n, is_png) in [(1, true), (1, false), (0, true), (2, false)] {
        let mut all = vec![(one(16, RED), false), (one(32, BLUE), true)];
        all.insert(n, (one(64, GREEN), is_png));
        let shown = see(folder.file("a.ico", make::ico(&all)));
        let sheet = shown.held().sheet;
        assert_eq!((sheet.which, sheet.count), (n as u32 + 1, 3));
        assert_eq!((sheet.size, shown.dot(5, 5)), ((64, 64), seen(GREEN)));
    }
    // One that moves is known to; one with a single picture does not.
    let dots = Dots::corners((40, 30));
    let moves = |frames| Png {
        frames,
        ..Png::default()
    };
    for (name, content, is) in [
        ("a.gif", make::gif(&dots, 3, false), true),
        ("b.gif", make::gif(&dots, 1, false), false),
        ("a.png", make::png(&dots, moves(3)), true),
        ("b.png", make::png(&dots, moves(1)), false),
    ] {
        let shown = see(folder.file(name, content));
        has_corners(&shown, (40, 30));
        assert_eq!(shown.held().sheet.moves, is, "{name}");
    }
}

#[test]
fn however_long_and_thin_nothing_is_missing() {
    let folder = Folder::new();
    for (size, less) in [
        ((1, 1), false),
        ((1, 16_384), false),
        ((1_080, 16_385), true),
        ((30_000, 40), true),
    ] {
        let dots = Dots::new(size, |x, y| match (x + y) % 3 {
            0 => RED,
            1 => GREEN,
            _ => BLUE,
        });
        let shown = see(folder.file("a.png", make::png(&dots, Png::default())));
        let held = shown.held();
        assert_eq!((held.size(), held.is_less()), (size, less));
        // A copy has each dot, though what is seen has not.
        let all: Vec<_> = dots.dots.iter().map(|d| seen(*d)).collect();
        assert!(shown.all() == all, "{size:?}");
    }
}

#[test]
fn what_is_too_large_is_smaller_or_said_to_be() {
    let folder = Folder::new();
    let over = |size: (u32, u32)| {
        let path = folder.file("large.png", make::plain_png(size, 90));
        see(path)
    };
    let full = over((8_000, 6_500));
    assert_eq!(full.held().sheet.held, (8_000, 6_500));
    assert!(!full.held().is_less());
    // One row more.
    let less = over((8_000, 6_501));
    assert!(less.held().is_less() && less.held().size() == (8_000, 6_501));
    assert!(less.held().has_all());
    less.near(7_999, 6_500, [90, 90, 90, 255]);
    let much = over((12_000, 9_000));
    assert!(much.held().is_less() && much.held().has_all());
    let limit = Limit::Picture {
        width: 16_001,
        height: 16_000,
        bytes: 400 << 20,
        dots: 256_000_000,
    };
    match over((16_001, 16_000)).why() {
        Some(Why::Failed(Reason::TooLarge { limit: is, .. })) => assert_eq!(is, limit),
        why => panic!("{why:?}"),
    }

    // One that says so of itself and is not: nothing is made of it beforehand.
    let mut liar = make::plain_png((16, 16), 90);
    liar[16..24].copy_from_slice(&[0, 0, 0x3E, 0x80, 0, 0, 0x3E, 0x80]);
    let check = crc(&liar[12..29]).to_be_bytes();
    liar[29..33].copy_from_slice(&check);
    let shown = see(folder.file("liar.png", liar));
    assert!(shown.why().is_some() || shown.content().partial.is_some());
}

/// A piece of a PNG.
fn piece(kind: &[u8; 4], inside: &[u8]) -> Vec<u8> {
    let all = [&kind[..], inside].concat();
    let length = (inside.len() as u32).to_be_bytes();
    [&length[..], &all, &crc(&all).to_be_bytes()].concat()
}

#[test]
fn what_is_behind_the_dots_counts_too() {
    let folder = Folder::new();
    let dots = Dots::corners((48, 32));
    let png = make::png(&dots.stored(6), Png::default());
    let (before, end) = png.split_at(png.len() - 12);
    let notes = piece(b"eXIf", &make::notes(6));
    // Much behind them, and dots in many pieces, of which some are of one length.
    let much = piece(b"teSt", &vec![7; 200_000]);
    let from = 8 + 25;
    assert_eq!(&before[from + 4..][..4], b"IDAT");
    let packed = &before[from + 8..before.len() - 4];
    let few: Vec<u8> = packed.chunks(5).flat_map(|p| piece(b"IDAT", p)).collect();
    for all in [
        [before, &notes, &much, end].concat(),
        [before, &much, &notes, end].concat(),
        [&before[..from], &few, &much, &notes, &much, end].concat(),
    ] {
        let seen = see(folder.file("a.png", all));
        has_corners(&seen, dots.size);
        assert_eq!(seen.content().partial, None);
    }
    // What looks like a piece within another is none.
    let within = [&few[..], &much].concat().repeat(3);
    let all = [before, &piece(b"teSt", &within), &notes, end].concat();
    let seen = see(folder.file("a.png", all));
    has_corners(&seen, dots.size);
    assert_eq!(seen.content().partial, None);
    // All dots are there, and the last piece is not whole.
    let gif = make::gif(&dots, 1, false);
    let more = make::gif(&dots, 2, false);
    for (name, all) in [
        ("a.png", &png[..png.len() - 12]),
        ("b.png", &png[..png.len() - 4]),
        ("c.png", &png[..png.len() - 1]),
        ("a.gif", &gif[..gif.len() - 1]),
        ("b.gif", &more[..gif.len() + 5]),
    ] {
        let seen = see(folder.file(name, all));
        let partial = seen.content().partial.expect(name);
        assert_eq!(partial.why, Some(Reason::Damaged), "{name}");
        assert!(seen.held().has_all(), "{name}");
    }
}

#[test]
fn a_profile_for_gray_is_also_for_gray_that_can_be_seen_through() {
    let folder = Folder::new();
    // As much light as the number says: on the screen that is a larger one.
    let icc = moxcms::ColorProfile::new_gray_with_gamma(1.0);
    let icc = icc.encode().unwrap();
    for (depth, clear) in [(1, false), (1, true), (2, false), (2, true)] {
        let mut info = png::Info::with_size(32, 32);
        info.color_type = if clear {
            png::ColorType::GrayscaleAlpha
        } else {
            png::ColorType::Grayscale
        };
        info.bit_depth = if depth == 1 {
            png::BitDepth::Eight
        } else {
            png::BitDepth::Sixteen
        };
        info.icc_profile = Some(icc.as_slice().into());
        let of = |seen: u8| {
            let mut dot = vec![128; depth];
            dot.extend(vec![seen; if clear { depth } else { 0 }]);
            dot
        };
        let mut to = Vec::new();
        let mut writer = png::Encoder::with_info(&mut to, info)
            .unwrap()
            .write_header()
            .unwrap();
        let row = [of(255).repeat(16), of(100).repeat(16)].concat();
        writer.write_image_data(&row.repeat(32)).unwrap();
        writer.finish().unwrap();
        let seen = see(folder.file("gray.png", to));
        seen.near(5, 5, [188, 188, 188, 255]);
        seen.near(25, 5, [188, 188, 188, if clear { 100 } else { 255 }]);
    }
}

/// <https://www.w3.org/TR/png-3/#D-CRCAppendix>
fn crc(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(u32::MAX, |mut crc, byte| {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = crc >> 1 ^ if crc & 1 == 1 { 0xEDB8_8320 } else { 0 };
        }
        crc
    })
}

#[test]
fn what_it_is_counts_and_not_what_it_is_called() {
    let folder = Folder::new();
    let dots = Dots::corners((48, 32));
    let png = see(folder.file("a.jpg", make::png(&dots, Png::default())));
    assert_eq!(png.view.actual, Some(Format::Png));
    has_corners(&png, dots.size);
    let jpeg = see(folder.file("a.png", make::jpeg(&dots, None)));
    assert_eq!(jpeg.view.actual, Some(Format::Jpeg));
    has_corners(&jpeg, dots.size);
    assert!(see(folder.file("b.png", "只有文字")).why().is_some());
    assert!(see(folder.file("b.ico", "只有文字")).why().is_some());
}
