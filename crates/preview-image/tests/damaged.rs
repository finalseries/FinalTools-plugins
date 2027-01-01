//! Files that are broken anywhere: each is shown, in part or not at all, and the next one as if nothing had been.
#![cfg(windows)]

mod common;

use common::make::{self, Dots, Png};
use common::{see, Folder};
use safe_read::{State, Why};

/// So many of each format, each other than all before.
const EACH: u32 = 100;

/// <https://en.wikipedia.org/wiki/Xorshift>
struct Dice(u32);

impl Dice {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as usize % below
    }
}

fn broken(whole: &[u8], dice: &mut Dice) -> Vec<u8> {
    let mut file = whole.to_vec();
    match dice.next(4) {
        0 => file.truncate(dice.next(whole.len())),
        1 => {
            // Where the numbers are.
            for _ in 0..3 {
                let at = dice.next(whole.len().min(200));
                file[at] = [0, 1, 0x7F, 0x80, 0xFF][dice.next(5)];
            }
        }
        2 => {
            for _ in 0..10 {
                let at = dice.next(whole.len());
                file[at] ^= 1 << dice.next(8);
            }
        }
        _ => {
            let at = dice.next(whole.len());
            let end = (at + dice.next(400)).min(whole.len());
            file.drain(at..end);
        }
    }
    file
}

#[test]
fn a_broken_file_harms_nothing() {
    let dots = Dots::new((90, 70), |x, y| {
        let n = (x * 7919 + y * 104_729) % 251;
        [
            n as u8,
            (x * 2) as u8,
            (y * 3) as u8,
            if x > 40 { 255 } else { 90 },
        ]
    });
    let notes = make::notes(6);
    let icc = moxcms::ColorProfile::new_display_p3().encode().unwrap();
    let all = Png {
        clear: true,
        notes: Some(&notes),
        icc: Some(&icc),
        frames: 2,
    };
    let few = Dots::corners((90, 70));
    let small = Dots::corners((32, 32));
    let files = [
        ("jpg", make::jpeg_so(&dots, Some(&notes), Some(&icc), false)),
        ("jpg", make::jpeg_so(&dots, Some(&notes), Some(&icc), true)),
        ("png", make::png(&dots, all)),
        ("gif", make::gif(&few, 2, true)),
        ("webp", make::webp(&dots, true, Some(&notes), Some(&icc))),
        ("bmp", make::bmp(&dots)),
        (
            "tif",
            make::tiff_so(&[dots.clone(), few.clone()], Some(6), Some(&icc)),
        ),
        (
            "ico",
            make::ico(&[(small.clone(), true), (small.clone(), false)]),
        ),
        ("heic", include_bytes!("../samples/small.heic").to_vec()),
        ("avif", include_bytes!("../samples/small.avif").to_vec()),
    ];
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some((extension, whole)) = files.get(n) else {
                    return;
                };
                let folder = Folder::new();
                let mut dice = Dice(0x9E37_79B9 ^ n as u32);
                let mut shown = 0;
                // With these Windows takes its time.
                let is_slow = ["heic", "avif"].contains(extension);
                let each = if is_slow { EACH / 4 } else { EACH };
                for n in 0..each {
                    let content = broken(whole, &mut dice);
                    let path = folder.file(&format!("{n}.{extension}"), &content);
                    let seen = see(&path);
                    match &seen.view.state {
                        State::Content(_) => shown += 1,
                        State::Card(card) => {
                            let is_said = matches!(
                                card.why,
                                Some(
                                    Why::Failed(_)
                                        | Why::Empty
                                        | Why::NoSupport(_)
                                        | Why::Unsupported(_)
                                )
                            );
                            assert!(is_said, "{n}.{extension}: {:?}", card.why);
                        }
                        state => panic!("{state:?}"),
                    }
                    assert!(std::fs::read(&path).unwrap() == content);
                    // Nobody holds it any more.
                    std::fs::remove_file(&path).unwrap();
                }
                println!("{extension}: {shown} of {each} show something");
                let good = see(folder.file(&format!("good.{extension}"), whole));
                assert!(good.held.is_some() || matches!(good.why(), Some(Why::NoSupport(_))));
            });
        }
    });
}
