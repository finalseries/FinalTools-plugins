//! Pictures that are inside of another file.
#![cfg(windows)]

mod common;

use common::make::{self, Dots, Png, BLUE, GREEN, RED, YELLOW};
use common::{see, Folder, Seen};
use safe_read::{Reason, Why};

fn cover(folder: &Folder, name: &str, bytes: &[u8]) -> Seen {
    see(folder.file(&format!("{name}.cover"), [b"cover", bytes].concat()))
}

#[test]
fn it_is_made_small_and_the_right_way_up() {
    let folder = Folder::new();
    let dots = Dots::corners((400, 200));
    let turned = dots.stored(6);
    let frames = Png {
        frames: 3,
        ..Png::default()
    };
    for (name, bytes, size) in [
        ("png", make::png(&dots, Png::default()), (64, 32)),
        ("jpeg", make::jpeg(&dots, None), (64, 32)),
        ("late", make::jpeg_so(&dots, None, None, true), (64, 32)),
        (
            "turned",
            make::jpeg(&turned, Some(&make::notes(6))),
            (64, 32),
        ),
        // Of what moves the first picture is enough.
        ("moves", make::png(&dots, frames), (64, 32)),
        // It is not made larger.
        (
            "little",
            make::jpeg(&Dots::corners((40, 20)), None),
            (40, 20),
        ),
    ] {
        let seen = cover(&folder, name, &bytes);
        assert_eq!(seen.held().size(), size, "{name}");
        let (right, bottom) = (size.0 - 5, size.1 - 5);
        for (x, y, colour) in [
            (5, 5, RED),
            (right, 5, GREEN),
            (5, bottom, BLUE),
            (right, bottom, YELLOW),
        ] {
            seen.near(x, y, make::seen(colour));
        }
    }
}

#[test]
fn what_is_damaged_too_large_or_something_else_is_none() {
    let folder = Folder::new();
    let whole = make::png(&Dots::corners((300, 300)), Png::default());
    let jpeg = make::jpeg(&Dots::corners((300, 300)), None);
    let large = make::plain_png((9_000, 6_000), 90);
    for (name, bytes) in [
        ("cut", &whole[..whole.len() / 2]),
        ("cut-jpeg", &jpeg[..jpeg.len() / 2]),
        ("large", &large),
        ("bmp", &make::bmp(&Dots::corners((30, 30)))),
        ("none", b""),
        ("text", b"https://example.com/cover.png"),
    ] {
        let why = cover(&folder, name, bytes).why();
        assert_eq!(why, Some(Why::Failed(Reason::Damaged)), "{name}");
    }
}
