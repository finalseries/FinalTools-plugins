//! A thousand files that were hit at random: every one of them is shown or says why not, and nobody hangs.
#![cfg(windows)]

mod common;

use std::time::Duration;

use common::*;
use safe_read::kind::Format;

const FILES: u64 = 1_000;
const AT_ONCE: u64 = 4;

/// The same numbers every time.
fn random(state: &mut u64) -> usize {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state >> 11) as usize
}

fn damaged(seed: u64) -> (String, Vec<u8>) {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let format = Format::ALL[seed as usize % Format::ALL.len()];
    let begin: &[u8] = match format {
        Format::Png => b"\x89PNG\r\n\x1a\n",
        Format::Jpeg => b"\xFF\xD8\xFF\xE0",
        Format::Gif => b"GIF89a",
        Format::WebP => b"RIFF\x10\0\0\0WEBP",
        Format::Pdf => b"%PDF-1.7\n",
        Format::Bmp => b"BM",
        Format::Tiff => b"II\x2A\0",
        Format::Ico => b"\0\0\x01\0\x01\0",
        Format::Zip => b"PK\x03\x04",
        Format::Heic => b"\0\0\0\x18ftypmif1\0\0\0\0miafheic",
        Format::Avif => b"\0\0\0\x18ftypmif1\0\0\0\0miafavif",
    };
    let mut bytes = begin.to_vec();
    bytes.extend((0..random(&mut state) % 9_000).map(|n| (n % 253) as u8));
    for _ in 0..random(&mut state) % 8 {
        let at = random(&mut state)
            % if random(&mut state).is_multiple_of(2) {
                32
            } else {
                bytes.len()
            };
        let to = random(&mut state) as u8;
        if let Some(byte) = bytes.get_mut(at) {
            *byte = to;
        }
    }
    if random(&mut state).is_multiple_of(4) {
        bytes.truncate(random(&mut state) % bytes.len());
    }
    (format!("{seed}.{}", format.extensions()[0]), bytes)
}

#[test]
fn a_thousand_damaged_files_all_come_to_something() {
    let folder = &Folder::new("damaged");
    std::thread::scope(|threads| {
        for lane in 0..AT_ONCE {
            threads.spawn(move || {
                let preview = Preview::new();
                for seed in (lane..FILES).step_by(AT_ONCE as usize) {
                    let (name, bytes) = damaged(seed);
                    preview.select(folder.file(&name, bytes));
                    let own = |v: &safe_read::View| v.name == name && settled(v);
                    preview.until(Duration::from_secs(12), own);
                }
            });
        }
    });
}
