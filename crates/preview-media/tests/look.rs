//! What comes of the files in a folder: `PREVIEW_MEDIA=<folder> cargo test -p preview-media --test look -- --ignored --nocapture`.
#![cfg(windows)]

mod common;

use std::sync::Mutex;
use std::time::{Duration, Instant};

use common::{play_of, seek, start, wait, Preview};
use safe_read::play::Going;

#[test]
#[ignore = "it is for looking, at files that are not here"]
fn look() {
    let folder = std::env::var_os("PREVIEW_MEDIA").expect("PREVIEW_MEDIA=<folder>");
    let all = std::fs::read_dir(folder).unwrap();
    let mut all: Vec<_> = all.map(|one| one.unwrap().path()).collect();
    all.sort();
    let all = Mutex::new(all);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let Some(path) = all.lock().unwrap().pop() else {
                    return;
                };
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                let preview = Preview::new();
                let since = Instant::now();
                let view = preview.show(&path);
                let took = since.elapsed();
                let Some(play) = play_of(&view).cloned() else {
                    println!("{name}: {took:?} {:?}", view.notes());
                    continue;
                };
                let media = play.media().clone();
                start(&play);
                wait(&name, || play.now().at > 300_000 || play.is_over());
                let mut said = format!("{name}: {took:?} {media:?}");
                if media.seeks {
                    play.tell(safe_read::play::Command::Pause);
                    for to in [0.4, 0.7] {
                        let to = to * media.length.unwrap() as f64 / 1e6;
                        said += &format!(" {to:.2}->{:.2}", seek(&play, to));
                    }
                }
                std::thread::sleep(Duration::from_millis(50));
                said += &format!(" {:?}", play.now().going == Going::Paused);
                println!("{said} {:?}", play.is_over());
            });
        }
    });
}

#[test]
#[ignore = "it is for looking, at a file that is not here"]
fn memory_over_time() {
    use safe_read::play::Command;
    let path = std::env::var_os("PREVIEW_MEDIA_FILE").expect("PREVIEW_MEDIA_FILE=<file>");
    let preview = Preview::new();
    let play = preview.play(&path);
    let id = common::children()[0];
    start(&play);
    let length = play.media().length.unwrap();
    let mut most = 0;
    let mut all = Vec::new();
    for n in 0..120_u64 {
        if n >= 30 && n % 6 == 0 {
            play.tell(Command::Seek(length * (n * 7 % 90) / 100));
        }
        let mut now = 0;
        for _ in 0..5 {
            std::thread::sleep(Duration::from_millis(20));
            now = now.max(common::memory(id) >> 20);
        }
        most = most.max(now);
        all.push(now);
        if play.is_over() {
            break;
        }
    }
    println!("{most} MB, {all:?}");
}
