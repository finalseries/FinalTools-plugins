//! Files that are broken anywhere: each is shown, in part or not at all, and the next one as if nothing had been.
#![cfg(windows)]

mod common;

use std::sync::atomic::{AtomicU32, Ordering};

use common::make::{mark, plain, Doc, Lock, PASSWORD};
use common::{open, show, Folder, Not};
use preview_pdf::part::{unlock, Draw};
use safe_read::{State, Why};

/// So many of each kind, each other than all before.
const EACH: u32 = 250;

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
    match dice.next(5) {
        0 => file.truncate(dice.next(whole.len())),
        1 => {
            // A number is another one, or none.
            for _ in 0..4 {
                let at = dice.next(whole.len());
                let digit = whole[at..].iter().position(u8::is_ascii_digit);
                if let Some(digit) = digit {
                    file[at + digit] = b"0123456789-. /"[dice.next(14)];
                }
            }
        }
        2 => {
            for _ in 0..10 {
                let at = dice.next(whole.len());
                file[at] ^= 1 << dice.next(8);
            }
        }
        3 => {
            let at = dice.next(whole.len());
            let end = (at + dice.next(400)).min(whole.len());
            file.drain(at..end);
        }
        _ => {
            // Something of it is where something else was.
            let (from, to) = (dice.next(whole.len()), dice.next(whole.len()));
            let length = dice.next(300).min(whole.len() - from.max(to));
            file[to..to + length].copy_from_slice(&whole[from..from + length]);
        }
    }
    file
}

fn kinds() -> Vec<Vec<u8>> {
    let mut streams = Doc::new();
    streams.packed = Some(6);
    let root = streams.marked(8);
    let mut locked = Doc::new();
    (locked.lock, locked.packed) = (Some(Lock::New256), Some(4));
    let locked_root = locked.marked(4);
    let mut rich = Doc::new();
    let form = rich.stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 100 40]",
        b"1 0 0 rg 0 0 100 40 re f",
    );
    let picture = rich.stream(
        "/Type /XObject /Subtype /Image /Width 40 /Height 30 /BitsPerComponent 8 \
         /ColorSpace /DeviceRGB /DecodeParms <</Predictor 12 /Colors 3 /Columns 40>>",
        &[2; 121 * 30],
    );
    let used = format!("/XObject <</F {form} 0 R /X {picture} 0 R>>");
    let draws = b"/F Do q 200 0 0 200 100 100 cm /X Do Q".to_vec();
    let all: Vec<_> = (1..=4)
        .map(|n| {
            (
                if n % 2 == 0 { draws.clone() } else { mark(n) },
                "/Rotate 90",
                &used[..],
            )
        })
        .collect();
    let (_, rich_root) = rich.pages(&all, "/AcroForm <</Fields [] /XFA (x)>>");
    vec![
        plain(6),
        streams.save(root),
        locked.save(locked_root),
        rich.save(rich_root),
    ]
}

#[test]
fn a_broken_file_harms_nothing() {
    let kinds = kinds();
    let (next, shown) = (AtomicU32::new(0), AtomicU32::new(0));
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| {
                let folder = Folder::new();
                loop {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    let Some(whole) = kinds.get((n / EACH) as usize) else {
                        return;
                    };
                    let mut dice = Dice(0x9E37_79B9_u32.wrapping_mul(n + 1) | 1);
                    let content = broken(whole, &mut dice);
                    let path = folder.file(&format!("{n}.pdf"), &content);
                    shown.fetch_add(u32::from(look(&path, n)), Ordering::Relaxed);
                    assert!(std::fs::read(&path).unwrap() == content);
                    // Nobody holds it any more.
                    std::fs::remove_file(&path).unwrap();
                }
            });
        }
    });
    println!("{shown:?} of {} show something", next.into_inner() - 6);
    let folder = Folder::new();
    let good = open(&folder.file("good.pdf", &kinds[0]));
    assert_eq!(good.page(6).unwrap().number(), 6);
}

/// Whether anything is seen of it.
fn look(path: &std::path::Path, n: u32) -> bool {
    let shown = show(path);
    if let State::Card(card) = &shown.view.state {
        let is_said = matches!(
            card.why,
            Some(Why::Failed(_) | Why::Empty | Why::Unsupported(_) | Why::Protected)
        );
        assert!(is_said, "{n}: {:?}", card.why);
        return false;
    }
    drop(shown);
    let pdf = open(path);
    if pdf.pages.borrow().is_empty() {
        let said = pdf.ask(unlock(PASSWORD), common::SOON);
        assert!(matches!(said, Some(Ok(_))), "{n}: {said:?}");
    }
    let mut seen = false;
    for page in [0, 1, 3] {
        match pdf.draw(Draw::all(page, (150, 200))) {
            Ok(_) => seen = true,
            Err(Not::Lost(_)) => {}
            Err(Not::Failed(failed)) => panic!("{n}: {failed:?}"),
        }
    }
    seen
}
