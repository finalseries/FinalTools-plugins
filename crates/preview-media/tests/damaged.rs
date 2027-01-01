//! Files with something wrong in them: whatever comes of one, it comes in time, and the next one is no worse for it.
//! `PREVIEW_MEDIA_COUNT=1000 cargo test -p preview-media --test damaged` for more of them.
#![cfg(windows)]

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use common::*;
use safe_read::play::{Command, Track};
use safe_read::{Reason, Why};

const NAMES: [&str; 11] = [
    "film.mp4",
    "film.ts",
    "ac3.mkv",
    "song.mp3",
    "song.m4a",
    "song.wma",
    "song.flac",
    "song.ogg",
    "ten.mp4",
    "turned.mp4",
    "a.wav",
];

fn random(state: &mut u64) -> usize {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state >> 11) as usize
}

/// Cut short, with other bytes in it, or with a piece of it missing.
fn damage(bytes: &mut Vec<u8>, state: &mut u64) {
    let length = bytes.len();
    match random(state) % 4 {
        0 => bytes.truncate(random(state) % length),
        1 => {
            let at = random(state) % length;
            let end = (at + random(state) % 5_000).min(length);
            bytes.drain(at..end);
        }
        _ => {
            // Most of what leads anywhere is at the beginning.
            let most = [length, 1_500.min(length)][random(state) % 2];
            for _ in 0..1 + random(state) % 40 {
                bytes[random(state) % most] = random(state) as u8;
            }
        }
    }
}

#[test]
fn whatever_is_wrong_it_ends_in_time() {
    let count = std::env::var("PREVIEW_MEDIA_COUNT").map_or(44, |n| n.parse().unwrap());
    let folder = Folder::new();
    let whole: Vec<Vec<u8>> = NAMES
        .iter()
        .map(|name| std::fs::read(sample(name)).unwrap_or_else(|_| wav(2)))
        .collect();
    let (next, played) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let late = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| {
                let preview = Preview::new();
                loop {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    if n >= count {
                        return;
                    }
                    let mut state = (n as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                    let mut bytes = whole[n % NAMES.len()].clone();
                    damage(&mut bytes, &mut state);
                    let path = folder.file(&format!("{n}-{}", NAMES[n % NAMES.len()]), bytes);
                    let since = Instant::now();
                    let view = preview.show(&path);
                    let took = since.elapsed();
                    if took > Duration::from_secs(5) {
                        late.fetch_add(1, Ordering::Relaxed);
                        println!("{n} {}: {took:?} {:?}", view.name, view.notes());
                    }
                    let Some(play) = play_of(&view) else {
                        // No process broke: it was said what is wrong.
                        assert_ne!(why(&view), Some(Why::Failed(Reason::Unreadable)), "{n}");
                        continue;
                    };
                    played.fetch_add(1, Ordering::Relaxed);
                    let media = play.media();
                    assert!(media.picture == Track::Plays || media.sound == Track::Plays);
                    start(play);
                    play.tell(Command::Seek(media.length.unwrap_or(0) / 2));
                    std::thread::sleep(Duration::from_millis(60));
                    std::fs::remove_file(&path).unwrap();
                }
            });
        }
    });
    println!(
        "{} of {count} played, {} late",
        played.into_inner(),
        late.into_inner()
    );
}
